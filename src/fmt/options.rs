use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::sort_order::SvelteSortOrder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum EndOfLine {
    Lf,
    Crlf,
    Cr,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum QuoteProps {
    AsNeeded,
    Consistent,
    Preserve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TrailingComma {
    All,
    Es5,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ObjectWrap {
    Preserve,
    Collapse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ArrowParens {
    Always,
    Avoid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ProseWrap {
    Always,
    Never,
    Preserve,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum WhitespaceSensitivity {
    Css,
    Strict,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AstroCompressHtml {
    Jsx,
    Html,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum EmbeddedFormatting {
    Auto,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum OperatorPosition {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Parser {
    #[serde(
        alias = "babel-flow",
        alias = "flow",
        alias = "acorn",
        alias = "espree",
        alias = "meriyah",
        alias = "hermes",
        alias = "oxc"
    )]
    Babel,
    #[serde(alias = "babel-ts", alias = "oxc-ts")]
    Typescript,
    Json,
    Json5,
    Jsonc,
    JsonStringify,
    Css,
    Scss,
    Less,
    Markdown,
    Mdx,
    Yaml,
    Graphql,
    Html,
    Vue,
    Angular,
    Lwc,
    Glimmer,
    Astro,
    Svelte,
}

impl Parser {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Babel => "babel",
            Self::Typescript => "typescript",
            Self::Json => "json",
            Self::Json5 => "json5",
            Self::Jsonc => "jsonc",
            Self::JsonStringify => "json-stringify",
            Self::Css => "css",
            Self::Scss => "scss",
            Self::Less => "less",
            Self::Markdown => "markdown",
            Self::Mdx => "mdx",
            Self::Yaml => "yaml",
            Self::Graphql => "graphql",
            Self::Html => "html",
            Self::Vue => "vue",
            Self::Angular => "angular",
            Self::Lwc => "lwc",
            Self::Glimmer => "glimmer",
            Self::Astro => "astro",
            Self::Svelte => "svelte",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Expand {
    Auto,
    Always,
    Never,
}

fn saturating_width<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u16>, D::Error> {
    let width = Option::<u64>::deserialize(deserializer)?;
    Ok(width.map(|width| u16::try_from(width).unwrap_or(u16::MAX)))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Options {
    #[serde(skip)]
    pub(crate) biome: Option<bool>,
    #[serde(skip)]
    pub(crate) oxfmt: Option<bool>,
    #[serde(skip)]
    pub(crate) svelte: Option<bool>,
    #[serde(skip)]
    pub(crate) parameter_decorators: Option<bool>,
    #[serde(skip)]
    pub(crate) json_comments: Option<bool>,
    #[serde(skip)]
    pub(crate) json_trailing_commas: Option<bool>,
    #[serde(skip)]
    pub(crate) expand: Option<Expand>,
    #[serde(skip)]
    pub(crate) css_modules: Option<bool>,
    #[serde(skip)]
    pub(crate) css_tailwind: Option<bool>,
    #[serde(skip)]
    pub(crate) python_markdown: bool,
    #[serde(default, deserialize_with = "saturating_width")]
    pub(crate) print_width: Option<u16>,
    pub(crate) tab_width: Option<u8>,
    pub(crate) use_tabs: Option<bool>,
    pub(crate) end_of_line: Option<EndOfLine>,
    pub(crate) semi: Option<bool>,
    pub(crate) single_quote: Option<bool>,
    pub(crate) jsx_single_quote: Option<bool>,
    pub(crate) quote_props: Option<QuoteProps>,
    pub(crate) trailing_comma: Option<TrailingComma>,
    pub(crate) bracket_spacing: Option<bool>,
    pub(crate) object_wrap: Option<ObjectWrap>,
    pub(crate) bracket_same_line: Option<bool>,
    pub(crate) arrow_parens: Option<ArrowParens>,
    pub(crate) prose_wrap: Option<ProseWrap>,
    pub(crate) html_whitespace_sensitivity: Option<WhitespaceSensitivity>,
    #[serde(rename = "astroCompressHTML")]
    pub(crate) astro_compress_html: Option<AstroCompressHtml>,
    pub(crate) astro_allow_shorthand: Option<bool>,
    pub(crate) astro_skip_frontmatter: Option<bool>,
    pub(crate) vue_indent_script_and_style: Option<bool>,
    pub(crate) svelte_indent_script_and_style: Option<bool>,
    pub(crate) svelte_sort_order: Option<SvelteSortOrder>,
    pub(crate) svelte_allow_shorthand: Option<bool>,
    pub(crate) embedded_language_formatting: Option<EmbeddedFormatting>,
    pub(crate) single_attribute_per_line: Option<bool>,
    pub(crate) experimental_ternaries: Option<bool>,
    pub(crate) experimental_operator_position: Option<OperatorPosition>,
    pub(crate) require_pragma: Option<bool>,
    pub(crate) insert_pragma: Option<bool>,
    pub(crate) parser: Option<Parser>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct FmtOptions {
    print_width: Option<u16>,
    tab_width: Option<u8>,
    use_tabs: Option<bool>,
    end_of_line: Option<EndOfLine>,
    semi: Option<bool>,
    single_quote: Option<bool>,
    jsx_single_quote: Option<bool>,
    quote_props: Option<QuoteProps>,
    trailing_comma: Option<TrailingComma>,
    bracket_spacing: Option<bool>,
    object_wrap: Option<ObjectWrap>,
    bracket_same_line: Option<bool>,
    arrow_parens: Option<ArrowParens>,
    prose_wrap: Option<ProseWrap>,
    html_whitespace_sensitivity: Option<WhitespaceSensitivity>,
    astro_compress_html: Option<AstroCompressHtml>,
    astro_allow_shorthand: Option<bool>,
    astro_skip_frontmatter: Option<bool>,
    vue_indent_script_and_style: Option<bool>,
    svelte_indent_script_and_style: Option<bool>,
    svelte_sort_order: Option<SvelteSortOrder>,
    svelte_allow_shorthand: Option<bool>,
    embedded_language_formatting: Option<EmbeddedFormatting>,
    single_attribute_per_line: Option<bool>,
    experimental_ternaries: Option<bool>,
    experimental_operator_position: Option<OperatorPosition>,
    require_pragma: Option<bool>,
    insert_pragma: Option<bool>,
}

const IGNORED_KEYS: &[&str] = &["$schema", "overrides", "filepath", "editorconfig"];

pub(crate) const PRETTIER_KEYS: &[&str] = &[
    "printWidth",
    "tabWidth",
    "useTabs",
    "endOfLine",
    "semi",
    "singleQuote",
    "jsxSingleQuote",
    "quoteProps",
    "trailingComma",
    "bracketSpacing",
    "objectWrap",
    "bracketSameLine",
    "arrowParens",
    "proseWrap",
    "htmlWhitespaceSensitivity",
    "astroCompressHTML",
    "astroAllowShorthand",
    "astroSkipFrontmatter",
    "vueIndentScriptAndStyle",
    "svelteIndentScriptAndStyle",
    "svelteSortOrder",
    "svelteAllowShorthand",
    "embeddedLanguageFormatting",
    "singleAttributePerLine",
    "experimentalTernaries",
    "experimentalOperatorPosition",
    "requirePragma",
    "insertPragma",
    "parser",
];

impl Options {
    pub(crate) fn from_json(map: &serde_json::Map<String, Value>, notes: &mut Vec<String>) -> Self {
        let mut known = serde_json::Map::new();
        for (key, value) in map {
            if PRETTIER_KEYS.contains(&key.as_str()) {
                drop(known.insert(key.clone(), value.clone()));
            } else if !IGNORED_KEYS.contains(&key.as_str()) {
                notes.push(format!("option `{key}` is not supported and was ignored"));
            }
        }
        let compress_html = match known.get("astroCompressHTML") {
            Some(Value::Bool(true)) => Some("html"),
            Some(Value::Bool(false)) => Some("none"),
            _ => None,
        };
        if let Some(name) = compress_html {
            drop(known.insert("astroCompressHTML".to_owned(), name.into()));
        }
        let mut options = Self::default();
        for (key, value) in known {
            let single = serde_json::Map::from_iter([(key.clone(), value.clone())]);
            match serde_json::from_value::<Self>(Value::Object(single)) {
                Ok(parsed) => options.layer(&parsed),
                Err(_) => notes.push(format!("option `{key}` has an invalid value {value}")),
            }
        }
        options.note_unsupported(notes);
        options
    }

    fn note_unsupported(&self, notes: &mut Vec<String>) {
        if self.experimental_ternaries == Some(true) {
            notes.push(
                "option `experimentalTernaries` is not supported by the oxc formatter and was ignored"
                    .to_owned(),
            );
        }
        if self.insert_pragma == Some(true) {
            notes.push("option `insertPragma` is not supported and was ignored".to_owned());
        }
    }

    pub(crate) const fn layer(&mut self, over: &Self) {
        macro_rules! take {
            ($($field:ident),*) => {
                $(if over.$field.is_some() { self.$field = over.$field; })*
            };
        }
        take!(
            biome,
            oxfmt,
            svelte,
            parameter_decorators,
            json_comments,
            json_trailing_commas,
            expand,
            css_modules,
            css_tailwind,
            print_width,
            tab_width,
            use_tabs,
            end_of_line,
            semi,
            single_quote,
            jsx_single_quote,
            quote_props,
            trailing_comma,
            bracket_spacing,
            object_wrap,
            bracket_same_line,
            arrow_parens,
            prose_wrap,
            html_whitespace_sensitivity,
            astro_compress_html,
            astro_allow_shorthand,
            astro_skip_frontmatter,
            vue_indent_script_and_style,
            svelte_indent_script_and_style,
            svelte_sort_order,
            svelte_allow_shorthand,
            embedded_language_formatting,
            single_attribute_per_line,
            experimental_ternaries,
            experimental_operator_position,
            require_pragma,
            insert_pragma,
            parser
        );
    }

    pub(crate) fn from_rasp(rasp: &FmtOptions, notes: &mut Vec<String>) -> Self {
        let options = Self {
            print_width: rasp.print_width,
            tab_width: rasp.tab_width,
            use_tabs: rasp.use_tabs,
            end_of_line: rasp.end_of_line,
            semi: rasp.semi,
            single_quote: rasp.single_quote,
            jsx_single_quote: rasp.jsx_single_quote,
            quote_props: rasp.quote_props,
            trailing_comma: rasp.trailing_comma,
            bracket_spacing: rasp.bracket_spacing,
            object_wrap: rasp.object_wrap,
            bracket_same_line: rasp.bracket_same_line,
            arrow_parens: rasp.arrow_parens,
            prose_wrap: rasp.prose_wrap,
            html_whitespace_sensitivity: rasp.html_whitespace_sensitivity,
            astro_compress_html: rasp.astro_compress_html,
            astro_allow_shorthand: rasp.astro_allow_shorthand,
            astro_skip_frontmatter: rasp.astro_skip_frontmatter,
            vue_indent_script_and_style: rasp.vue_indent_script_and_style,
            svelte_indent_script_and_style: rasp.svelte_indent_script_and_style,
            svelte_sort_order: rasp.svelte_sort_order,
            svelte_allow_shorthand: rasp.svelte_allow_shorthand,
            embedded_language_formatting: rasp.embedded_language_formatting,
            single_attribute_per_line: rasp.single_attribute_per_line,
            experimental_ternaries: rasp.experimental_ternaries,
            experimental_operator_position: rasp.experimental_operator_position,
            require_pragma: rasp.require_pragma,
            insert_pragma: rasp.insert_pragma,
            ..Self::default()
        };
        options.note_unsupported(notes);
        options
    }

    pub(crate) fn print_width_or(&self, fallback: u16) -> u16 {
        self.print_width.unwrap_or(fallback)
    }

    pub(crate) fn tab_width_or(&self, fallback: u8) -> u8 {
        self.tab_width.unwrap_or(fallback)
    }

    pub(crate) fn tabs(&self) -> bool {
        self.use_tabs.unwrap_or(false)
    }

    pub(crate) fn single_quote(&self) -> bool {
        self.single_quote.unwrap_or(false)
    }

    pub(crate) fn embedded_formatting(&self) -> bool {
        self.embedded_language_formatting != Some(EmbeddedFormatting::Off)
    }

    pub(crate) fn line_ending_for(&self, text: &str) -> EndOfLine {
        match self.end_of_line.unwrap_or(EndOfLine::Lf) {
            EndOfLine::Auto => {
                let bytes = text.as_bytes();
                match memchr::memchr2(b'\r', b'\n', bytes) {
                    Some(at) if bytes.get(at) == Some(&b'\r') => {
                        if bytes.get(at + 1) == Some(&b'\n') {
                            EndOfLine::Crlf
                        } else {
                            EndOfLine::Cr
                        }
                    }
                    _ => EndOfLine::Lf,
                }
            }
            other => other,
        }
    }
}

#[cfg(feature = "js")]
mod oxc_mapping {
    use oxc_formatter::{
        ArrowParentheses, BracketSpacing, JsFormatOptions, QuoteProperties, QuoteStyle, Semicolons,
        TrailingCommas,
    };
    use oxc_formatter_core::{
        CoreFormatOptions, FormatOptions, IndentStyle, IndentWidth, LineEnding, LineWidth,
    };
    use oxc_formatter_css::CssFormatOptions;
    use oxc_formatter_graphql::GraphqlFormatOptions;
    use oxc_formatter_htmlish::{
        AstroCompressHtml as Compress, HtmlishFormatOptions, WhitespaceSensitivity as Sensitivity,
    };
    use oxc_formatter_json::{JsonFormatOptions, JsonVariant};
    use oxc_formatter_markdown::MarkdownFormatOptions;
    use oxc_formatter_toml::TomlFormatOptions;
    use oxc_formatter_yaml::YamlFormatOptions;

    use super::{
        ArrowParens, AstroCompressHtml, EndOfLine, ObjectWrap, OperatorPosition, Options,
        ProseWrap, QuoteProps, TrailingComma, WhitespaceSensitivity,
    };

    impl Options {
        pub(crate) fn core(&self, line_ending: EndOfLine) -> CoreFormatOptions {
            CoreFormatOptions {
                indent_style: if self.tabs() {
                    IndentStyle::Tab
                } else {
                    IndentStyle::Space
                },
                indent_width: IndentWidth::try_from(self.tab_width_or(2).clamp(1, 24))
                    .unwrap_or_default(),
                line_width: LineWidth::try_from(
                    self.print_width_or(80)
                        .clamp(LineWidth::MIN, LineWidth::MAX),
                )
                .unwrap_or_default(),
                line_ending: match line_ending {
                    EndOfLine::Crlf => LineEnding::Crlf,
                    EndOfLine::Cr => LineEnding::Cr,
                    EndOfLine::Lf | EndOfLine::Auto => LineEnding::Lf,
                },
            }
        }

        fn trailing(&self) -> TrailingComma {
            self.trailing_comma.unwrap_or(TrailingComma::All)
        }

        pub(crate) fn js(&self, core: CoreFormatOptions) -> JsFormatOptions {
            let mut options = JsFormatOptions::default();
            options.apply_core(core);
            let quote = |single| {
                if single {
                    QuoteStyle::Single
                } else {
                    QuoteStyle::Double
                }
            };
            options.quote_style = quote(self.single_quote());
            options.jsx_quote_style = quote(self.jsx_single_quote.unwrap_or(false));
            options.quote_properties = match self.quote_props.unwrap_or(QuoteProps::AsNeeded) {
                QuoteProps::AsNeeded => QuoteProperties::AsNeeded,
                QuoteProps::Consistent => QuoteProperties::Consistent,
                QuoteProps::Preserve => QuoteProperties::Preserve,
            };
            options.trailing_commas = match self.trailing() {
                TrailingComma::All => TrailingCommas::All,
                TrailingComma::Es5 => TrailingCommas::Es5,
                TrailingComma::None => TrailingCommas::None,
            };
            options.semicolons = if self.semi.unwrap_or(true) {
                Semicolons::Always
            } else {
                Semicolons::AsNeeded
            };
            options.arrow_parentheses = match self.arrow_parens.unwrap_or(ArrowParens::Always) {
                ArrowParens::Always => ArrowParentheses::Always,
                ArrowParens::Avoid => ArrowParentheses::AsNeeded,
            };
            options.bracket_spacing = BracketSpacing::from(self.bracket_spacing.unwrap_or(true));
            options.bracket_same_line = self.bracket_same_line.unwrap_or(false);
            options.single_attribute_per_line = self.single_attribute_per_line.unwrap_or(false);
            options.object_wrap = match self.object_wrap.unwrap_or(ObjectWrap::Preserve) {
                ObjectWrap::Preserve => oxc_formatter::ObjectWrap::Preserve,
                ObjectWrap::Collapse => oxc_formatter::ObjectWrap::Collapse,
            };
            options.operator_position = match self
                .experimental_operator_position
                .unwrap_or(OperatorPosition::End)
            {
                OperatorPosition::Start => oxc_formatter::OperatorPosition::Start,
                OperatorPosition::End => oxc_formatter::OperatorPosition::End,
            };
            options.html_whitespace_sensitivity_ignore =
                self.html_whitespace_sensitivity == Some(WhitespaceSensitivity::Ignore);
            options.expand_broken_unions = self.oxfmt == Some(true);
            options
        }

        pub(crate) fn css(
            &self,
            core: CoreFormatOptions,
            variant: oxc_formatter_css::CssVariant,
        ) -> CssFormatOptions {
            let mut options = CssFormatOptions {
                variant,
                ..CssFormatOptions::default()
            };
            options.apply_core(core);
            options.quote_style = if self.single_quote() {
                oxc_formatter_css::QuoteStyle::Single
            } else {
                oxc_formatter_css::QuoteStyle::Double
            };
            options.trailing_commas = match self.trailing() {
                TrailingComma::All | TrailingComma::Es5 => {
                    oxc_formatter_css::TrailingCommas::Always
                }
                TrailingComma::None => oxc_formatter_css::TrailingCommas::Never,
            };
            options
        }

        pub(crate) fn json(
            &self,
            core: CoreFormatOptions,
            variant: JsonVariant,
        ) -> JsonFormatOptions {
            let mut options = JsonFormatOptions {
                variant,
                ..JsonFormatOptions::default()
            };
            options.apply_core(core);
            options.trailing_commas = match self.trailing() {
                TrailingComma::All | TrailingComma::Es5 => {
                    oxc_formatter_json::TrailingCommas::Always
                }
                TrailingComma::None => oxc_formatter_json::TrailingCommas::Never,
            };
            options.bracket_spacing =
                oxc_formatter_json::BracketSpacing::from(self.bracket_spacing.unwrap_or(true));
            options.object_wrap = match self.object_wrap.unwrap_or(ObjectWrap::Preserve) {
                ObjectWrap::Preserve => oxc_formatter_json::ObjectWrap::Preserve,
                ObjectWrap::Collapse => oxc_formatter_json::ObjectWrap::Collapse,
            };
            options.quote_style = if self.single_quote() {
                oxc_formatter_json::QuoteStyle::Single
            } else {
                oxc_formatter_json::QuoteStyle::Double
            };
            options.quote_properties = match self.quote_props.unwrap_or(QuoteProps::AsNeeded) {
                QuoteProps::AsNeeded => oxc_formatter_json::QuoteProperties::AsNeeded,
                QuoteProps::Consistent => oxc_formatter_json::QuoteProperties::Consistent,
                QuoteProps::Preserve => oxc_formatter_json::QuoteProperties::Preserve,
            };
            options
        }

        pub(crate) fn yaml(&self, core: CoreFormatOptions) -> YamlFormatOptions {
            let mut options = YamlFormatOptions::default();
            options.apply_core(core);
            options.prose_wrap = match self.prose_wrap.unwrap_or(ProseWrap::Preserve) {
                ProseWrap::Preserve => oxc_formatter_yaml::ProseWrap::Preserve,
                ProseWrap::Always => oxc_formatter_yaml::ProseWrap::Always,
                ProseWrap::Never => oxc_formatter_yaml::ProseWrap::Never,
            };
            options.quote_style = if self.single_quote() {
                oxc_formatter_yaml::QuoteStyle::Single
            } else {
                oxc_formatter_yaml::QuoteStyle::Double
            };
            options.bracket_spacing =
                oxc_formatter_yaml::BracketSpacing::from(self.bracket_spacing.unwrap_or(true));
            options.trailing_commas = match self.trailing() {
                TrailingComma::All | TrailingComma::Es5 => {
                    oxc_formatter_yaml::TrailingCommas::Always
                }
                TrailingComma::None => oxc_formatter_yaml::TrailingCommas::Never,
            };
            options
        }

        pub(crate) fn markdown(&self, core: CoreFormatOptions) -> MarkdownFormatOptions {
            let mut options = MarkdownFormatOptions::default();
            options.apply_core(core);
            options.prose_wrap = match self.prose_wrap.unwrap_or(ProseWrap::Preserve) {
                ProseWrap::Preserve => oxc_formatter_markdown::ProseWrap::Preserve,
                ProseWrap::Always => oxc_formatter_markdown::ProseWrap::Always,
                ProseWrap::Never => oxc_formatter_markdown::ProseWrap::Never,
            };
            options.quote_style = if self.single_quote() {
                oxc_formatter_markdown::QuoteStyle::Single
            } else {
                oxc_formatter_markdown::QuoteStyle::Double
            };
            options.python_markdown = self.python_markdown;
            options
        }

        pub(crate) fn toml(&self, core: CoreFormatOptions) -> TomlFormatOptions {
            let mut options = TomlFormatOptions::default();
            options.apply_core(core);
            options.trailing_commas = match self.trailing() {
                TrailingComma::All | TrailingComma::Es5 => {
                    oxc_formatter_toml::TrailingCommas::Always
                }
                TrailingComma::None => oxc_formatter_toml::TrailingCommas::Never,
            };
            options
        }

        pub(crate) fn graphql(&self, core: CoreFormatOptions) -> GraphqlFormatOptions {
            let mut options = GraphqlFormatOptions::default();
            options.apply_core(core);
            options.bracket_spacing =
                oxc_formatter_graphql::BracketSpacing::from(self.bracket_spacing.unwrap_or(true));
            options
        }

        pub(crate) fn htmlish(&self, core: CoreFormatOptions) -> HtmlishFormatOptions {
            let mut options = HtmlishFormatOptions::default();
            options.apply_core(core);
            options.whitespace_sensitivity = match self
                .html_whitespace_sensitivity
                .unwrap_or(WhitespaceSensitivity::Css)
            {
                WhitespaceSensitivity::Css => Sensitivity::Css,
                WhitespaceSensitivity::Strict => Sensitivity::Strict,
                WhitespaceSensitivity::Ignore => Sensitivity::Ignore,
            };
            options.astro_compress_html = match self.astro_compress_html {
                Some(AstroCompressHtml::Html) => Compress::Html,
                Some(AstroCompressHtml::None) => Compress::None,
                Some(AstroCompressHtml::Jsx) | None => Compress::Jsx,
            };
            options.astro_allow_shorthand = self.astro_allow_shorthand;
            options.astro_skip_frontmatter = self.astro_skip_frontmatter.unwrap_or(false);
            options.bracket_same_line = self.bracket_same_line.unwrap_or(false);
            options.single_attribute_per_line = self.single_attribute_per_line.unwrap_or(false);
            options.jsx_single_quote = self.jsx_single_quote.unwrap_or(false);
            options.vue_indent_script_and_style = self.vue_indent_script_and_style.unwrap_or(false);
            options
        }
    }
}
