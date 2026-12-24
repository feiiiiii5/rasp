use std::path::{Path, PathBuf};

const DEEPEST: usize = 3;
const NOT_SITES: &[&str] = &[
    "node_modules",
    "vendor",
    "examples",
    "example",
    "fixtures",
    "templates",
    "test",
    "tests",
];
const BUILT: &[&str] = &["dist", "build", "public", "out", "_site"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output {
    Folder(&'static str),
    Server(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Site {
    kind: &'static str,
    home: PathBuf,
    output: Output,
}

fn named(name: &str, stem: &str) -> bool {
    ["js", "mjs", "cjs", "ts", "mts", "cts"]
        .iter()
        .any(|extension| {
            name.strip_prefix(stem)
                .and_then(|rest| rest.strip_prefix('.'))
                == Some(extension)
        })
}

fn compact(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == '\'' { '"' } else { c })
        .collect()
}

fn generator(path: &Path) -> Option<(&'static str, Output)> {
    let name = path.file_name()?.to_str()?;
    let found = if named(name, "astro.config") {
        ("Astro", Output::Folder("dist"))
    } else if named(name, "next.config") {
        let output = if compact(path).contains("output:\"export\"") {
            Output::Folder("out")
        } else {
            Output::Server("next build && next start")
        };
        ("Next.js", output)
    } else if named(name, "nuxt.config") {
        ("Nuxt", Output::Folder(".output/public"))
    } else if named(name, "svelte.config") {
        let text = compact(path);
        if text.contains("adapter-static") {
            ("SvelteKit", Output::Folder("build"))
        } else if text.contains("kit:{") {
            ("SvelteKit", Output::Server("vite build && vite preview"))
        } else {
            return None;
        }
    } else if named(name, "docusaurus.config") {
        ("Docusaurus", Output::Folder("build"))
    } else if named(name, "eleventy.config") || name == ".eleventy.js" {
        ("Eleventy", Output::Folder("_site"))
    } else if name == "_config.yml" {
        ("Jekyll", Output::Folder("_site"))
    } else if ["hugo.toml", "hugo.yaml", "hugo.yml", "hugo.json"].contains(&name)
        || (["config.toml", "config.yaml", "config.yml"].contains(&name)
            && compact(path).to_lowercase().contains("baseurl"))
    {
        ("Hugo", Output::Folder("public"))
    } else if named(name, "config") && path.parent()?.file_name()? == ".vitepress" {
        ("VitePress", Output::Folder(".vitepress/dist"))
    } else {
        return None;
    };
    Some(found)
}

fn sites(root: &Path) -> Vec<Site> {
    let roots = [root.to_path_buf()];
    let walked = crate::tools::paths(&roots, |builder| {
        _ = builder
            .hidden(false)
            .max_depth(Some(DEEPEST + 1))
            .filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                name != ".git" && (entry.depth() == 0 || !NOT_SITES.contains(&name.as_ref()))
            });
    });
    let mut found: Vec<Site> = walked
        .filter(|path| path.is_file())
        .filter_map(|path| {
            let (kind, output) = generator(&path)?;
            let mut home = path.parent()?;
            if kind == "VitePress" {
                home = home.parent()?;
            }
            Some(Site {
                kind,
                home: home.strip_prefix(root).ok()?.to_path_buf(),
                output,
            })
        })
        .collect();
    if found.is_empty() {
        found.extend(BUILT.iter().find_map(|dir| {
            let built = root.join(dir);
            (built.join("index.html").is_file() || built.join("sitemap.xml").is_file()).then_some(
                Site {
                    kind: "built",
                    home: PathBuf::new(),
                    output: Output::Folder(dir),
                },
            )
        }));
    }
    found.sort_by(|a, b| a.home.cmp(&b.home).then_with(|| a.kind.cmp(b.kind)));
    found.dedup_by(|a, b| a.home == b.home);
    found
}

fn joined(home: &Path, folder: &str) -> String {
    home.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .chain([folder.to_owned()])
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn suggestion(root: &Path) -> Option<String> {
    let all = sites(root);
    let site = all
        .iter()
        .find(|site| matches!(site.output, Output::Folder(_)))
        .or_else(|| all.first())?;
    let place = if site.home.as_os_str().is_empty() {
        "here".to_owned()
    } else {
        format!("in {}", joined(&site.home, "").trim_end_matches('/'))
    };
    let mut text = match site.output {
        Output::Folder(folder) => format!(
            "{} site {place}: to audit every page with Lighthouse, add this to rasp.toml, build the site and run `rasp audit web`\n\n[audit.web]\ndir = {}\n",
            site.kind,
            toml::Value::String(joined(&site.home, folder))
        ),
        Output::Server(start) => format!(
            "{} site {place}: to audit every page of its sitemap with Lighthouse, add this to rasp.toml, start the site with `{start}` and run `rasp audit web`\n\n[audit.web]\nurls = [\"http://localhost:{}\"]\nsitemap = true\n",
            site.kind,
            if site.kind == "Next.js" { 3000 } else { 4173 }
        ),
    };
    let others: Vec<String> = all
        .iter()
        .filter(|other| other.home != site.home)
        .map(|other| {
            let home = joined(&other.home, "");
            let home = home.trim_end_matches('/');
            format!(
                "{} in {}",
                other.kind,
                if home.is_empty() { "." } else { home }
            )
        })
        .collect();
    if !others.is_empty() {
        text.push_str("\nother sites found: ");
        text.push_str(&others.join(", "));
        text.push('\n');
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::suggestion;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, content) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        dir
    }

    fn suggested(files: &[(&str, &str)]) -> Option<String> {
        suggestion(project(files).path())
    }

    fn table(text: &str) -> toml::Table {
        let (_, table) = text.split_once("\n\n").unwrap();
        let (table, _) = table.split_once("\n\n").unwrap_or((table, ""));
        table.parse().unwrap()
    }

    #[test]
    fn every_generator_suggests_its_own_output_folder() {
        for (file, content, kind, dir) in [
            ("site/astro.config.mjs", "", "Astro", "site/dist"),
            (
                "next.config.ts",
                "export default { output: 'export' }",
                "Next.js",
                "out",
            ),
            ("nuxt.config.ts", "", "Nuxt", ".output/public"),
            (
                "svelte.config.js",
                "import a from '@sveltejs/adapter-static'",
                "SvelteKit",
                "build",
            ),
            ("hugo.toml", "", "Hugo", "public"),
            (
                "config.toml",
                "baseURL = 'https://a.test'",
                "Hugo",
                "public",
            ),
            (".eleventy.js", "", "Eleventy", "_site"),
            ("eleventy.config.js", "", "Eleventy", "_site"),
            (
                "website/docusaurus.config.js",
                "",
                "Docusaurus",
                "website/build",
            ),
            (
                "docs/.vitepress/config.mts",
                "",
                "VitePress",
                "docs/.vitepress/dist",
            ),
            ("_config.yml", "", "Jekyll", "_site"),
            ("public/index.html", "", "built", "public"),
        ] {
            let text = suggested(&[(file, content)]).unwrap();
            assert!(text.starts_with(&format!("{kind} site ")), "{file}: {text}");
            assert_eq!(
                table(&text)["audit"]["web"]["dir"].as_str(),
                Some(dir),
                "{file}"
            );
        }
    }

    #[test]
    fn a_site_that_needs_a_server_is_audited_through_its_sitemap() {
        for (file, content, port) in [
            ("next.config.js", "module.exports = {}", 3000),
            ("svelte.config.js", "export default { kit: {} }", 4173),
        ] {
            let table = table(&suggested(&[(file, content)]).unwrap());
            let web = &table["audit"]["web"];
            assert_eq!(
                web["urls"][0].as_str(),
                Some(format!("http://localhost:{port}").as_str())
            );
            assert_eq!(web["sitemap"].as_bool(), Some(true));
        }
    }

    #[test]
    fn other_files_and_fixtures_are_not_sites() {
        for files in [
            &[("config.toml", "name = 'x'")][..],
            &[("svelte.config.js", "export default {}")],
            &[("tests/fixtures/astro.config.mjs", "")],
            &[("examples/blog/astro.config.mjs", "")],
            &[("a/b/c/d/astro.config.mjs", "")],
            &[("dist/main.js", "")],
        ] {
            assert_eq!(suggested(files), None, "{files:?}");
        }
        let two = suggested(&[("docs/hugo.toml", ""), ("web/astro.config.mjs", "")]).unwrap();
        assert!(
            two.ends_with("\nother sites found: Astro in web\n"),
            "{two}"
        );
    }
}
