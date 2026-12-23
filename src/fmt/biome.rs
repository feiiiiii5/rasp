use anyhow::{Result, anyhow, bail};
use biome_formatter::{
    AttributePosition, BracketSameLine, BracketSpacing, Expand, IndentStyle, IndentWidth,
    LineEnding, LineWidth, QuoteStyle,
};
use biome_js_formatter::context::{
    ArrowParentheses, JsFormatOptions, OperatorLinebreak, QuoteProperties, Semicolons,
    TrailingCommas,
};
use biome_js_parser::JsParserOptions;
use biome_languages::javascript::LanguageVariant;
use biome_languages::{CssFileSource, JsFileSource, JsonFileSource};
use camino::Utf8Path;

use super::Group;
use super::options::{
    ArrowParens, EndOfLine, OperatorPosition, Options, QuoteProps, TrailingComma,
};

pub(crate) const fn handles(group: Group, ext: &str) -> bool {
    match group {
        Group::Script | Group::Json | Group::Graphql => true,
        Group::Css => matches!(ext.as_bytes(), b"css"),
        _ => false,
    }
}

struct Common {
    indent_style: IndentStyle,
    indent_width: IndentWidth,
    line_width: LineWidth,
    line_ending: LineEnding,
    bracket_spacing: BracketSpacing,
    expand: Expand,
}

fn common(options: &Options, text: &str) -> Common {
    let line_ending = match options.end_of_line {
        Some(EndOfLine::Crlf) => LineEnding::Crlf,
        Some(EndOfLine::Cr) => LineEnding::Cr,
        Some(EndOfLine::Auto) if text.contains("\r\n") => LineEnding::Crlf,
        _ => LineEnding::Lf,
    };
    Common {
        indent_style: if options.use_tabs.unwrap_or(true) {
            IndentStyle::Tab
        } else {
            IndentStyle::Space
        },
        indent_width: options
            .tab_width
            .and_then(|w| IndentWidth::try_from(w).ok())
            .unwrap_or_default(),
        line_width: options
            .print_width
            .and_then(|w| LineWidth::try_from(w).ok())
            .unwrap_or_default(),
        line_ending,
        bracket_spacing: BracketSpacing::from(options.bracket_spacing.unwrap_or(true)),
        expand: match options.expand {
            Some(super::options::Expand::Always) => Expand::Always,
            Some(super::options::Expand::Never) => Expand::Never,
            _ => Expand::Auto,
        },
    }
}

const fn quote(single: Option<bool>) -> QuoteStyle {
    if matches!(single, Some(true)) {
        QuoteStyle::Single
    } else {
        QuoteStyle::Double
    }
}

pub(crate) fn format(path: &str, group: Group, options: &Options, text: &str) -> Result<String> {
    let path = Utf8Path::new(path);
    match group {
        Group::Script => script(path, options, text),
        Group::Json => json(path, options, text),
        Group::Css => css(path, options, text),
        Group::Graphql => graphql(options, text),
        _ => bail!("biome does not format {path}"),
    }
}

fn script(path: &Utf8Path, options: &Options, text: &str) -> Result<String> {
    let mut source = JsFileSource::try_from(path).map_err(|e| anyhow!("{e:?}"))?;
    if source.variant() == LanguageVariant::Standard && !source.is_typescript() {
        source = source.with_variant(LanguageVariant::Jsx);
    }
    let parser = JsParserOptions {
        parse_class_parameter_decorators: options.parameter_decorators == Some(true),
    };
    let parsed = biome_js_parser::parse(text, source, parser);
    if parsed.has_errors() {
        bail!("biome could not parse {path}");
    }
    let c = common(options, text);
    let format = JsFormatOptions::new(source)
        .with_indent_style(c.indent_style)
        .with_indent_width(c.indent_width)
        .with_line_width(c.line_width)
        .with_line_ending(c.line_ending)
        .with_bracket_spacing(c.bracket_spacing)
        .with_expand(c.expand)
        .with_quote_style(quote(options.single_quote))
        .with_jsx_quote_style(quote(options.jsx_single_quote))
        .with_quote_properties(match options.quote_props {
            Some(QuoteProps::Preserve) => QuoteProperties::Preserve,
            _ => QuoteProperties::AsNeeded,
        })
        .with_trailing_commas(match options.trailing_comma {
            Some(TrailingComma::None) => TrailingCommas::None,
            Some(TrailingComma::Es5) => TrailingCommas::Es5,
            _ => TrailingCommas::All,
        })
        .with_semicolons(if options.semi == Some(false) {
            Semicolons::AsNeeded
        } else {
            Semicolons::Always
        })
        .with_arrow_parentheses(match options.arrow_parens {
            Some(ArrowParens::Avoid) => ArrowParentheses::AsNeeded,
            _ => ArrowParentheses::Always,
        })
        .with_bracket_same_line(BracketSameLine::from(
            options.bracket_same_line.unwrap_or(false),
        ))
        .with_attribute_position(if options.single_attribute_per_line == Some(true) {
            AttributePosition::Multiline
        } else {
            AttributePosition::Auto
        })
        .with_operator_linebreak(match options.experimental_operator_position {
            Some(OperatorPosition::Start) => OperatorLinebreak::Before,
            _ => OperatorLinebreak::After,
        });
    let formatted = biome_js_formatter::format_node(format, &parsed.syntax(), Vec::new())?;
    Ok(formatted.print()?.into_code())
}

fn json(path: &Utf8Path, options: &Options, text: &str) -> Result<String> {
    use biome_json_formatter::context::{JsonFormatOptions, TrailingCommas as JsonCommas};
    use biome_json_parser::JsonParserOptions;

    let source = JsonFileSource::try_from(path).unwrap_or_else(|_| JsonFileSource::json());
    let parser = JsonParserOptions {
        allow_comments: options.json_comments == Some(true) || source.allow_comments(),
        allow_trailing_commas: options.json_trailing_commas == Some(true)
            || source.allow_trailing_commas(),
    };
    let parsed = biome_json_parser::parse_json(text, parser);
    if parsed.has_errors() {
        bail!("biome could not parse {path}");
    }
    let mut c = common(options, text);
    if options.expand.is_none() && path.file_name() == Some("package.json") {
        c.expand = Expand::Always;
    }
    let commas = if source.allow_trailing_commas()
        && matches!(options.trailing_comma, Some(TrailingComma::All))
    {
        JsonCommas::All
    } else {
        JsonCommas::None
    };
    let format = JsonFormatOptions::new()
        .with_indent_style(c.indent_style)
        .with_indent_width(c.indent_width)
        .with_line_width(c.line_width)
        .with_line_ending(c.line_ending)
        .with_bracket_spacing(c.bracket_spacing)
        .with_expand(c.expand)
        .with_trailing_commas(commas);
    let formatted = biome_json_formatter::format_node(format, &parsed.syntax())?;
    Ok(formatted.print()?.into_code())
}

fn css(path: &Utf8Path, options: &Options, text: &str) -> Result<String> {
    use biome_css_formatter::context::CssFormatOptions;
    use biome_css_parser::CssParserOptions;

    let source = CssFileSource::try_from(path).unwrap_or_else(|_| CssFileSource::css());
    let mut parser = CssParserOptions::default();
    if options.css_modules != Some(false) {
        parser = parser.allow_css_modules();
    }
    if options.css_tailwind == Some(true) {
        parser = parser.allow_tailwind_directives();
    }
    let parsed = biome_css_parser::parse_css(text, source, parser);
    if parsed.has_errors() {
        bail!("biome could not parse {path}");
    }
    let c = common(options, text);
    let format = CssFormatOptions::new(source)
        .with_indent_style(c.indent_style)
        .with_indent_width(c.indent_width)
        .with_line_width(c.line_width)
        .with_line_ending(c.line_ending)
        .with_quote_style(quote(options.single_quote));
    let formatted = biome_css_formatter::format_node(format, &parsed.syntax())?;
    Ok(formatted.print()?.into_code())
}

fn graphql(options: &Options, text: &str) -> Result<String> {
    use biome_graphql_formatter::context::GraphqlFormatOptions;

    let parsed = biome_graphql_parser::parse_graphql(text);
    if parsed.has_errors() {
        bail!("biome could not parse graphql");
    }
    let c = common(options, text);
    let format = GraphqlFormatOptions::new()
        .with_indent_style(c.indent_style)
        .with_indent_width(c.indent_width)
        .with_line_width(c.line_width)
        .with_line_ending(c.line_ending)
        .with_bracket_spacing(c.bracket_spacing)
        .with_quote_style(quote(options.single_quote));
    let formatted = biome_graphql_formatter::format_node(format, &parsed.syntax())?;
    Ok(formatted.print()?.into_code())
}
