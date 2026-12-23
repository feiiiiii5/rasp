use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Lang {
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    Java,
    Kotlin,
    Swift,
    C,
    Cpp,
    CSharp,
    Ruby,
    Php,
    Shell,
    PowerShell,
    Terraform,
    Nix,
    Css,
    Scss,
    Html,
    Vue,
    Svelte,
    Astro,
    Markdown,
    Json,
    Jsonc,
    Toml,
    Yaml,
    Sql,
    Dockerfile,
    Makefile,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentStyle {
    CLike,
    Hash,
    HashPython,
    Markup,
    MarkupWithScript,
    Sql,
    None,
}

impl Lang {
    pub(crate) fn detect(path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        let lower = name.to_ascii_lowercase();
        let ext = lower.rsplit_once('.').map_or("", |(_, ext)| ext);
        let by_extension = Self::from_extension(ext);
        if name.starts_with("dockerfile.") && by_extension != Self::Text {
            return by_extension;
        }
        Self::from_name(&lower).unwrap_or(by_extension)
    }

    fn from_name(lower: &str) -> Option<Self> {
        let lang = match lower {
            "dockerfile" | "containerfile" => Self::Dockerfile,
            "makefile" | "gnumakefile" | "justfile" => Self::Makefile,
            "tsconfig.json" | "jsconfig.json" | "turbo.json" | "biome.json" | "deno.json"
            | "devcontainer.json" | ".eslintrc.json" | "tslint.json" | ".babelrc"
            | "settings.json" | "extensions.json" | "launch.json" | "tasks.json"
            | "keybindings.json" | ".swcrc" | "nest-cli.json" | "knip.json" | "components.json"
            | ".oxlintrc.json" | "renovate.json" => Self::Jsonc,
            ".gitignore" | ".dockerignore" | ".npmignore" | ".prettierignore"
            | ".gitattributes" | ".editorconfig" | ".env" | ".env.example" | "codeowners" => {
                Self::Text
            }
            _ if lower.starts_with("dockerfile.") || lower.ends_with(".dockerfile") => {
                Self::Dockerfile
            }
            _ if lower.starts_with("tsconfig.")
                && std::path::Path::new(lower)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json")) =>
            {
                Self::Jsonc
            }
            _ => return None,
        };
        Some(lang)
    }

    fn from_extension(ext: &str) -> Self {
        match ext {
            "rs" => Self::Rust,
            "ts" | "tsx" | "mts" | "cts" => Self::TypeScript,
            "js" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "py" | "pyi" => Self::Python,
            "go" => Self::Go,
            "java" => Self::Java,
            "kt" | "kts" => Self::Kotlin,
            "swift" => Self::Swift,
            "c" | "h" => Self::C,
            "cc" | "cpp" | "cxx" | "hpp" | "hh" => Self::Cpp,
            "cs" => Self::CSharp,
            "rb" | "rake" => Self::Ruby,
            "php" => Self::Php,
            "sh" | "bash" | "zsh" | "fish" => Self::Shell,
            "ps1" | "psm1" | "psd1" => Self::PowerShell,
            "tf" | "tfvars" | "hcl" => Self::Terraform,
            "nix" => Self::Nix,
            "css" => Self::Css,
            "scss" | "sass" | "less" => Self::Scss,
            "html" | "htm" | "xml" => Self::Html,
            "vue" => Self::Vue,
            "svelte" => Self::Svelte,
            "astro" => Self::Astro,
            "md" | "mdx" | "markdown" => Self::Markdown,
            "json" | "jsonl" | "geojson" | "webmanifest" => Self::Json,
            "jsonc" | "json5" | "code-workspace" => Self::Jsonc,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" => Self::Sql,
            _ => Self::Text,
        }
    }

    pub(crate) const fn comment_style(self) -> CommentStyle {
        match self {
            Self::Rust
            | Self::TypeScript
            | Self::JavaScript
            | Self::Go
            | Self::Java
            | Self::Kotlin
            | Self::Swift
            | Self::C
            | Self::Cpp
            | Self::CSharp
            | Self::Php
            | Self::Css
            | Self::Scss
            | Self::Jsonc
            | Self::Terraform => CommentStyle::CLike,
            Self::Python => CommentStyle::HashPython,
            Self::Ruby
            | Self::Shell
            | Self::PowerShell
            | Self::Nix
            | Self::Toml
            | Self::Yaml
            | Self::Dockerfile
            | Self::Makefile => CommentStyle::Hash,
            Self::Html | Self::Markdown => CommentStyle::Markup,
            Self::Vue | Self::Svelte | Self::Astro => CommentStyle::MarkupWithScript,
            Self::Sql => CommentStyle::Sql,
            Self::Json | Self::Text => CommentStyle::None,
        }
    }

    pub(crate) const fn is_code(self) -> bool {
        !matches!(
            self,
            Self::Markdown | Self::Json | Self::Jsonc | Self::Toml | Self::Yaml | Self::Text
        )
    }

    pub(crate) const fn is_js_family(self) -> bool {
        matches!(
            self,
            Self::TypeScript | Self::JavaScript | Self::Vue | Self::Svelte | Self::Astro
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Lang;

    #[test]
    fn detects_common_files() {
        assert_eq!(Lang::detect("src/main.rs"), Lang::Rust, "rust");
        assert_eq!(
            Lang::detect("apps/web/tsconfig.base.json"),
            Lang::Jsonc,
            "tsconfig"
        );
        assert_eq!(
            Lang::detect("Dockerfile.prod"),
            Lang::Dockerfile,
            "dockerfile"
        );
        assert_eq!(
            Lang::detect("dockerfile.prod"),
            Lang::Dockerfile,
            "lowercase"
        );
        assert_eq!(Lang::detect("Dockerfile.go"), Lang::Dockerfile, "variant");
        assert_eq!(Lang::detect("a/b/x.tsx"), Lang::TypeScript, "tsx");
        assert_eq!(Lang::detect("package.json"), Lang::Json, "json");
    }

    #[test]
    fn a_module_named_dockerfile_is_source_code() {
        assert_eq!(
            Lang::detect("templates/dockerfile.py"),
            Lang::Python,
            "python"
        );
        assert_eq!(Lang::detect("pkg/dockerfile.go"), Lang::Go, "go");
        assert_eq!(
            Lang::detect("src/dockerfile.ts"),
            Lang::TypeScript,
            "typescript"
        );
    }
}
