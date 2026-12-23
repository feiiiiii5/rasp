use cow_utils::CowUtils;
use oxc_css_parser::ast::{
    ComponentValue, Declaration, InterpolableIdent, QualifiedRule, SimpleBlock, Statement,
    UnknownQualifiedRule,
};

use oxc_span::Span;

use oxc_formatter_core::{
    SourceText, arena_cow_str,
    builders::{block_indent, hard_line_break, if_group_breaks, indent, space, text, token},
    write,
};

use crate::{
    comments::{
        Gap, classify_gap, flush_trailing_inside_comments, is_suppression_comment,
        last_line_has_inline_comment, write_comments, write_statement_separator,
        write_trailing_same_line_comments,
    },
    format::to_span,
    options::CssVariant,
    print::{
        CssFormatter, at_rule, block_comment_end, format_with, has_comments_between, is_glued,
        less, postcss_simple_vars, scss, selector,
        value::{self, ValueContext},
        write_maybe_lowercase,
    },
};

/// End offset of a statement, extended over a trailing semicolon
/// (oxc-css-parser's spans exclude it; postcss's `locEnd` includes it,
/// and blank-line detection counts from after the `;`).
pub(super) fn stmt_end(stmt: &Statement<'_>, f: &CssFormatter<'_, '_>) -> u32 {
    end_with_semicolon(stmt.span().end, f)
}

/// Extends `end` over any whitespace, comments and a final `;` in the source.
///
/// NOTE: `oxc-css-parser` records no `;` span, so this scans the source.
/// Recording it in the parser would retire the scan (the comments are in the comment store too).
/// End of an at-rule's params region: the block start, or (without a block) the span end,
/// extended over a trailing `;` and shrunk back so the `;` itself stays outside the region.
pub(super) fn params_region_end<'a>(
    block: Option<&SimpleBlock<'a>>,
    span_end: u32,
    f: &CssFormatter<'_, 'a>,
) -> u32 {
    block.map_or_else(
        || {
            let with_semi = end_with_semicolon(span_end, f);
            if with_semi > span_end { with_semi - 1 } else { span_end }
        },
        |block| block.span.start,
    )
}

pub(super) fn end_with_semicolon(end: u32, f: &CssFormatter<'_, '_>) -> u32 {
    let source = f.context().source_text();
    let bytes = source.as_bytes();
    let mut i = end as usize;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        // Skip a block comment between the statement and its `;`
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i = block_comment_end(&source, i);
            continue;
        }
        break;
    }
    if i < bytes.len() && bytes[i] == b';' { u32::try_from(i + 1).unwrap_or(end) } else { end }
}

fn is_else(statement: &Statement<'_>, source: SourceText<'_>) -> bool {
    matches!(statement, Statement::AtRule(at_rule) if source.text_for(&to_span(at_rule.name.span())) == "else")
}

/// Emits `statements` separated by hard lines, preserving at most one blank line
/// between consecutive statements, flushing comments at their source positions.
/// Trailing same-line comments are only claimed when they end before `upper`
/// (a block's closing `}`), so inline rules don't steal comments that belong
/// to the parent. Pass `u32::MAX` at the stylesheet root.
/// `style_attribute`: the statements are an HTML `style` attribute's own, sharing a line when they fit.
///
/// Mirrors Prettier's `printSequence`.
pub(super) fn write_statement_sequence_bounded<'a>(
    statements: &[Statement<'a>],
    upper: u32,
    style_attribute: bool,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    // postcss "swallow": a `;`-less placeholder statement absorbs the following
    // statements as a verbatim prelude until a source `;` ends it,
    // so prettier does NOT add a `;` to a declaration that lands in that run
    // (`${m}\ncolor: red` -> no `;`, but `${m}\ncolor: red;\nx: 1` -> `x: 1;`).
    // Track that run so swallowed declarations keep a source-driven `;`.
    let mut swallowed = false;
    let mut follows_swallowed = false;
    for (i, stmt) in statements.iter().enumerate() {
        let start = stmt.span().start;
        let mut is_glued = false;
        if i > 0 {
            let prev_end = stmt_end(&statements[i - 1], f);
            is_glued = prev_end == start;
            let joins_else =
                is_else(stmt, source) && f.context().comments().iter_before(start).next().is_none();
            // Trailing comment on the same line as the previous statement
            // (but not one that sits after the NEXT statement on that line).
            write_trailing_same_line_comments(prev_end, upper.min(start), f);
            // The gap considered is from the end of the previous statement to the
            // next printed position (comment or stmt).
            let next_start =
                f.context().comments().peek().map_or(start, |c| c.span.start.min(start));
            let gap = classify_gap(source.bytes_range(prev_end, next_start));
            // A `;`-less css-in-js placeholder keeps whether whitespace follows it (none / space / newline):
            // its content is unknown, so `${a}${b}` may be one token (as Prettier does).
            // Other statements always start on a new line.
            if gap == Gap::None
                && let Statement::Placeholder(previous) = &statements[i - 1]
                && prev_end == previous.span.end
            {
                if prev_end < next_start {
                    write!(f, space());
                }
            } else if follows_swallowed
                && let gap_text = source.slice_range(prev_end, start)
                && gap_text.trim_ascii().is_empty()
            {
                write!(f, text(gap_text));
            } else if joins_else {
                write!(f, space());
            } else {
                write_statement_separator(gap, style_attribute, f);
            }
        }

        let leading = f.context().comments().take_before(start);
        let is_suppressed = leading.last().is_some_and(|&c| is_suppression_comment(source, c));
        if let Some(last) = leading.last() {
            write_comments(leading, style_attribute, f);
            let gap = classify_gap(source.bytes_range(last.span.end, start));
            write_statement_separator(gap, style_attribute, f);
        }
        let end = stmt_end(stmt, f);
        // `stmt_end` already consumes a trailing `;`,
        // so a source `;` is present exactly when it advanced past the raw statement span.
        let has_source_semicolon = end > stmt.span().end;
        if is_suppressed {
            write!(f, text(source.slice_range(start, end)));
        } else if swallowed && let Statement::Declaration(decl) = stmt {
            // Inside a swallowed run: keep the source `;` instead of forcing one
            write_declaration(decl, f);
            if has_source_semicolon {
                write!(f, ";");
            }
        } else if style_attribute
            && i + 1 == statements.len()
            && let Statement::Declaration(decl) = stmt
        {
            // The last declaration's `;` only when the attribute breaks
            write_declaration(decl, f);
            write!(f, if_group_breaks(&token(";")));
        } else {
            write_statement(stmt, f);
        }
        // A `;`-less placeholder opens a swallowed run; any source `;` closes it
        let swallows = !has_source_semicolon
            && (matches!(stmt, Statement::Placeholder(_))
                || (swallowed && matches!(stmt, Statement::Declaration(_))));
        follows_swallowed = swallows && (follows_swallowed || (swallowed && !is_glued));
        swallowed = swallows;
        // A suppressed statement printed its comments verbatim; any other comment left here has a position
        // the statement printer does not claim (`&:extend(a) /* c */;`), so it trails the statement
        if is_suppressed {
            f.context().comments().take_before(end);
        } else {
            value::flush_trailing_value_comments(end, f);
        }
    }
    if let Some(last) = statements.last() {
        write_trailing_same_line_comments(stmt_end(last, f), upper, f);
    }
}

/// Dispatch a single statement.
pub(super) fn write_statement<'a>(stmt: &Statement<'a>, f: &mut CssFormatter<'_, 'a>) {
    match stmt {
        Statement::QualifiedRule(rule) => write_qualified_rule(rule, f),
        Statement::UnknownQualifiedRule(rule) => write_unknown_qualified_rule(rule, f),
        Statement::Declaration(decl) => {
            write_declaration(decl, f);
            if decl.name.has_placeholder() {
                // A css-in-js `${foo}: ${bar}` declaration keeps the source `;`
                // (Prettier preserves it: `${foo}: ${bar};` vs `${foo}: ${bar}`).
                let end = decl.span().end;
                if end_with_semicolon(end, f) > end {
                    write!(f, ";");
                }
            } else if !matches!(decl.value.last(), Some(ComponentValue::SassNestingDeclaration(_)))
                || decl.name.is_custom_property()
            {
                // No `;` after a nested declaration block (`background: { ... }`),
                // except a custom-property rule block (`--p: { ... };`).
                // The `--*` exception is a known divergence (Prettier leaves the block `;`-less).
                write!(f, ";");
            }
        }
        Statement::AtRule(at_rule) => {
            let was = f.context().in_control_directive().replace(false);
            at_rule::write_at_rule(at_rule, f);
            f.context().in_control_directive().set(was);
        }
        // A css-in-js placeholder standing in for a whole statement (`${mixin}`).
        // The host replaces the marker with `${expr}`; no separator is added here
        // (the statement loop and the host's template own that).
        Statement::Placeholder(placeholder) => {
            super::write_placeholder(placeholder, f);
            // Preserve a trailing `;` from the source
            // (Prettier keeps `${foo};` as `${foo};` and `${foo}` as `${foo}`):
            // the `;` is consumed by the statement separator, so recover it from the source gap.
            let end = placeholder.span.end;
            if end_with_semicolon(end, f) > end {
                write!(f, ";");
            }
        }
        Statement::LessVariableDeclaration(decl) => {
            if less::write_less_variable_declaration(decl, f) {
                write!(f, ";");
            }
        }
        Statement::LessMixinDefinition(def) => less::write_less_mixin_definition(def, f),
        Statement::LessConditionalQualifiedRule(rule) => {
            less::write_less_conditional_qualified_rule(rule, f);
        }
        Statement::LessMixinCall(call) => {
            less::write_less_mixin_call_statement(call, f);
            write!(f, ";");
        }
        Statement::SassVariableDeclaration(decl) => {
            scss::write_sass_variable_declaration(decl, f);
            write!(f, ";");
        }
        Statement::PostcssSimpleVarDeclaration(decl) => {
            postcss_simple_vars::write_postcss_simple_var_declaration(decl, f);
            write!(f, ";");
        }
        Statement::SassIfAtRule(if_rule) => {
            let was = f.context().in_control_directive().replace(true);
            scss::write_sass_if_at_rule(if_rule, f);
            f.context().in_control_directive().set(was);
        }
        Statement::UnknownSassAtRule(unknown) => {
            // Same string-params contract as the Unknown prelude in `write_at_rule`:
            // Prettier prints unknown at-rule params verbatim.
            let name_span = to_span(unknown.name.span());
            at_rule::write_at_rule_name(name_span, f);
            let region_end = params_region_end(unknown.block.as_ref(), unknown.span.end, f);
            let prelude_start =
                unknown.prelude.as_ref().map_or(region_end, |prelude| prelude.span().start);
            at_rule::write_verbatim_at_rule_tail(
                name_span.end,
                prelude_start,
                unknown.block.as_ref(),
                region_end,
                f,
            );
        }
        Statement::KeyframeBlock(keyframe_block) => {
            let start = keyframe_block.selectors[0].span().start;
            if has_comments_between(start, keyframe_block.block.span.start, f) {
                write_verbatim_prelude_rule(start, &keyframe_block.block, false, f);
                return;
            }
            for (i, sel) in keyframe_block.selectors.iter().enumerate() {
                if i > 0 {
                    write!(f, [",", hard_line_break()]);
                }
                selector::write_keyframe_selector(sel, f);
            }
            write!(f, space());
            write_block(&keyframe_block.block, f);
        }
        Statement::LessExtendRule(rule) => {
            less::write_less_extend_rule(rule, f);
            write!(f, ";");
        }
        // Not yet ported: emit the original source verbatim.
        // - LessFunctionCall
        // - LessVariableCall
        _ => {
            let span = to_span(stmt.span());
            let source = f.context().source_text();
            write!(f, text(source.text_for(&span)));
            f.context().comments().take_before(span.end);
            write!(f, ";");
        }
    }
}

/// Mirrors Prettier's `css-rule`.
fn write_qualified_rule<'a>(rule: &QualifiedRule<'a>, f: &mut CssFormatter<'_, 'a>) {
    let sel_start = rule.selector.span().start;
    let block_start = rule.block.span().start;
    // Comments inside the selector (both `//` and `/* */`) make Prettier print the raw selector verbatim (`selector-unknown`).
    // Reordering them would change which compound they annotate.
    // A trailing `//` comment pushes `{` to the next line.
    if has_comments_between(sel_start, block_start, f) {
        write_verbatim_prelude_rule(sel_start, &rule.block, false, f);
        return;
    }
    selector::write_selector_list(&rule.selector, selector::SelectorListStyle::Hard, f);
    write!(f, space());
    let is_icss = selector::is_icss_selector(&rule.selector);
    let was = f.context().in_icss_rule().replace(is_icss);
    write_block(&rule.block, f);
    f.context().in_icss_rule().set(was);
}

/// A declaration-shaped rule with a raw prelude
/// (`sans: "Sans" { ... }`; see `UnknownQualifiedRule` in `oxc-css-parser`).
/// Prettier prints the prelude verbatim, interior whitespace and newlines included,
/// unlike selector garbage mode's collapsing.
fn write_unknown_qualified_rule<'a>(rule: &UnknownQualifiedRule<'a>, f: &mut CssFormatter<'_, 'a>) {
    write_verbatim_prelude_rule(rule.span.start, &rule.block, false, f);
}

/// Prelude printed verbatim from `start` to the block,
/// then the block (Prettier's `selector-unknown` path).
/// Comments inside the prelude ride the verbatim slice;
/// a trailing `//` comment pushes `{` to the next line (`lastLineHasInlineComment`).
/// `adjust` = Less preludes run number/string adjustment;
/// CSS raw preludes and commented selectors stay byte-verbatim.
pub(super) fn write_verbatim_prelude_rule<'a>(
    start: u32,
    block: &SimpleBlock<'a>,
    adjust: bool,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    let block_start = block.span.start;
    let raw = source.slice_range(start, block_start).trim_end();
    let _ = f.context().comments().take_before(block_start);
    if adjust {
        value::write_adjusted_verbatim(raw, f);
    } else {
        write!(f, text(raw));
    }
    if last_line_has_inline_comment(raw) {
        write!(f, hard_line_break());
    } else {
        write!(f, space());
    }
    write_block(block, f);
}

/// Mirrors Prettier's `css-decl`.
/// Writes no `;`: the caller does.
pub(super) fn write_declaration<'a>(decl: &Declaration<'a>, f: &mut CssFormatter<'_, 'a>) {
    write_declaration_until(decl, None, f);
}

fn is_selector_with_call(after_colon: &str) -> bool {
    !after_colon.starts_with(|c: char| c.is_ascii_whitespace())
        && ["}(", "`("].iter().any(|call| after_colon.contains(call))
}

/// [`write_declaration`] whose trailing comments wrap up to `tail_end` instead of its `;`
/// (a `@supports` declaration's `)`).
pub(super) fn write_declaration_until<'a>(
    decl: &Declaration<'a>,
    tail_end: Option<u32>,
    f: &mut CssFormatter<'_, 'a>,
) {
    let source = f.context().source_text();
    if let Some(ComponentValue::SassNestingDeclaration(nesting)) = decl.value.last()
        && is_selector_with_call(source.slice_range(decl.colon_span.end, nesting.block.span.start))
    {
        write_verbatim_prelude_rule(decl.span.start, &nesting.block, false, f);
        return;
    }
    let name_span = to_span(decl.name.span());
    let prop = source.text_for(&name_span);
    let is_custom_property = decl.name.is_custom_property();
    // postcss keeps the IE `*color` prefix as part of the prop, so Prettier preserves it
    if decl.name_prefix {
        write!(f, text("*"));
    }
    if decl.name.has_placeholder() {
        // A css-in-js placeholder property name (`${foo}: ...`, `${a}-${b}: ...`) holds typed markers
        // the host replaces with `${expr}`; never lowercase it like a real property.
        selector::write_interpolable_ident(&decl.name, f);
    } else if is_custom_property
        || f.context().in_less_detached().get()
        || f.context().in_icss_rule().get()
    {
        // Custom property names are case-sensitive: decided on the decoded name,
        // so an escaped `\-\-Foo` keeps its source spelling too (`write_maybe_lowercase` only sees the literal `--`).
        // Less detached rulesets (`parentNode.variable`) and ICSS rules (`insideIcssRuleNode`) keep property-name casing as well.
        write!(f, text(prop));
    } else {
        write_maybe_lowercase(prop, f);
    }
    // An interpolated name (`#{/* c */ $p}`) prints its comments as written
    value::claim_comments_in(name_span, f);
    let colon_end = decl.colon_span.end;
    let value_start = decl.value.first().map(|value| value.span().start);
    let between_upper = value_start.unwrap_or(colon_end);
    let trimmed_between = source.slice_range(name_span.end, between_upper).trim_ascii();
    let mut between_breaks = false;
    let after_line_comment = matches!(f.options().variant, crate::options::CssVariant::Scss)
        && f.context().comments().iter_before(between_upper).last().is_some_and(|c| c.inline);
    // A Less merge marker (`prop+: val` / `prop+_: val`)
    // glues to the property name and its spaces drop, leaving only `:`
    // (as Prettier since #19517; the SPACED `+_` is ours alone, postcss-less cannot parse it).
    // Comments around the marker keep the verbatim path.
    let merge_marker =
        decl.less_property_merge.as_ref().map(|merge| to_span(merge.span)).filter(|span| {
            source.slice_range(name_span.end, span.start).trim_ascii().is_empty()
                && source.slice_range(span.end, between_upper).trim_ascii() == ":"
        });
    if let Some(span) = merge_marker {
        write!(f, [text(source.text_for(&span)), ":"]);
        if value_start.is_some() {
            write!(f, space());
        }
    } else if tail_end.is_some() {
        value::write_colon(decl.colon_span.start, f);
        value::flush_trailing_value_comments(between_upper, f);
        if value_start.is_some() {
            write!(f, space());
        }
    } else {
        if matches!(decl.value.first(), Some(ComponentValue::SassNestingDeclaration(_)))
            && trimmed_between.starts_with("/*")
            && !source.slice_range(name_span.end, between_upper).starts_with("/*")
        {
            write!(f, space());
        }
        between_breaks = write_between(name_span.end, colon_end, value_start, f);
    }
    // A custom property's whitespace-only value is printed as written, `!important` glued to it
    let mut verbatim_empty_value = false;
    if decl.value.is_empty() {
        // An empty value prints as `prop:;`, except a custom property's whitespace-only value,
        // which is its value: `--x: ;` substitutes a space where `--x:;` substitutes nothing, so it is kept verbatim.
        // Scan up to the `;`, the `}`, the `)` or the `!important` in the source.
        if is_custom_property {
            let colon_end = decl.colon_span.end;
            let bytes = source.as_bytes();
            let mut i = colon_end as usize;
            while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            verbatim_empty_value = match &decl.important {
                Some(important) => i == important.span.start as usize,
                None => matches!(bytes.get(i), None | Some(b';' | b'}' | b')')),
            };
            if verbatim_empty_value && i > colon_end as usize {
                let gap = source.slice_range(colon_end, u32::try_from(i).unwrap());
                write!(f, text(if gap.contains(['\n', '\r']) { " " } else { gap }));
            }
        }
    } else {
        // `filter: progid:...` values are printed verbatim
        // (the parser accepts the prefix case-insensitively; postcss rejects an uppercase one).
        let value_start = decl.value[0].span().start;
        let value_end = decl.value[decl.value.len() - 1].span().end;
        let value_text = source.slice_range(value_start, value_end);
        if value_text
            .as_bytes()
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"progid:"))
        {
            value::write_verbatim_value(Span::new(value_start, value_end), f);
        } else if value_text.contains('\\')
            && (value_text.contains("\\(") || value_text.contains("\\)"))
            && value_text.contains('\n')
        {
            // Escaped parens break postcss's value parser:
            // the whole value is a `value-unknown`, printed verbatim.
            value::write_verbatim_value(Span::new(value_start, value_end), f);
        } else if decl.value.len() > 1
            && value::is_one_interpolated_string(value_text)
            // Only when oxc-css-parser split ONE string apart (no gaps between parts).
            && decl.value.windows(2).all(|w| {
                is_glued(w[0].span(), w[1].span())
            })
        {
            // A string containing SCSS interpolation that `oxc-css-parser` tokenized apart (`"#{".5"}"`):
            // print the pieces glued.
            // Numbers get normalized, strings keep their quotes.
            // Interpolation among the pieces → `value-unknown`: verbatim,
            // except bare quoted numbers, which postcss saw unquoted.
            value::write_requoted_verbatim(Span::new(value_start, value_end), f);
        } else if is_custom_property && value_text.starts_with('{') {
            if value_text.trim_end().ends_with('}')
                && value_text.bytes().filter(|&b| b == b'{').count() == 1
            {
                // `--prop: { decls };` custom-property rule blocks
                // (postcss re-parses these as a rule): print the token stream as a block.
                value::flush_value_comments(value_start, f);
                write_custom_property_block(value_text, f);
            } else {
                // Unparsable rule-ish value (e.g. missing `;` swallowed the following declarations):
                // keep the source verbatim.
                write!(f, text(value_text));
            }
            // The raw text includes any comments; drop them from the cursor.
            let _ = f.context().comments().take_before(value_end);
        } else if is_custom_property && has_line_comment_in_interpolation(value_text) {
            value::write_verbatim_value(Span::new(value_start, value_end), f);
        } else if decl.value_is_raw && is_custom_property {
            // Text the typed grammar could not read (`--z: */;`, `--x: 1px !foo;`, // Scss `--x: // (\n);`):
            // verbatim in every variant (DIVERGENCES.md#custom-property-raw-verbatim).
            // A `//` comment needs its line break
            let holds_comment =
                value_text.contains("/*") || value_text.contains('\n') && value_text.contains("//");
            if value_text.contains('{') && !holds_comment {
                value::flush_value_comments(value_start, f);
                let normalized = normalize_custom_property_braces(value_text);
                write!(f, text(f.allocator().alloc_str(&normalized)));
                value::claim_comments_in(Span::new(value_start, value_end), f);
            } else {
                value::write_verbatim_value(Span::new(value_start, value_end), f);
            }
        } else {
            // Typed values, plus a normal property's raw `<any-value>` fallback:
            // the spec says that value is component values,
            // so raw there is only a hole in our grammar and the value writer lays it out like typed tokens.
            let values = decl.value;
            // The decoded name: an escaped `\66ont` is still `font` to the value rules
            let prop_lower = match &decl.name {
                InterpolableIdent::Literal(ident) => ident.name,
                _ => prop,
            }
            .cow_to_ascii_lowercase();
            let prop_lower: &'a str = arena_cow_str(&prop_lower, f);

            let ctx = ValueContext {
                decl_prop: Some(prop_lower),
                // Prettier applies `removeLines` to `composes` values.
                no_break: prop_lower == "composes",
                // Prettier's printer counts a multi-line between's FULL width,
                // so the first trailing comment always wraps.
                tail_break: between_breaks,
                after_line_comment,
                ..ValueContext::default()
            };

            // The `;` position bounds wrapped trailing comments.
            // Only when such comments exist (keeps simple declarations on the single-component fast path).
            let decl_end_pre = decl.span().end;
            let bound = tail_end.unwrap_or_else(|| {
                let semi = end_with_semicolon(decl_end_pre, f);
                if semi > decl_end_pre { semi - 1 } else { decl_end_pre }
            });
            // A single interpolated component is exempt,
            // its fill-chunk fit ignores the line tail (see `is_single_sass_interpolation`).
            let has_tail = decl.important.is_none()
                && !value::is_single_sass_interpolation(values)
                && f.context().comments().iter_before(bound).any(|c| c.span.start >= value_end);
            let ctx = ValueContext { tail_bound: has_tail.then_some(bound), ..ctx };
            // `prop: <values> { decls }`:
            // A trailing nested block hugs the declaration; leading values are space-joined flat.
            if let Some(ComponentValue::SassNestingDeclaration(nesting)) = values.last() {
                for v in &values[..values.len() - 1] {
                    value::write_list_element(v, ctx, f);
                    write!(f, space());
                }
                value::flush_value_comments(nesting.block.span.start, f);
                write_block(&nesting.block, f);
                return;
            }
            value::write_declaration_value(values, ctx, f);
        }
    }
    if let Some(important) = &decl.important {
        if verbatim_empty_value {
            value::write_important_annotation(important, f);
        } else {
            value::write_trailing_important(important, f);
        }
    }
    write_terminator_tail_comments(decl.span().end, f);
}

/// Prettier prints the WHOLE `raws.between`
/// (prop → value, `:` and any comments included) trimmed but otherwise verbatim,
/// with a space before a leading `//` comment, then the separator before the value.
/// When its last line holds a `//` (`lastLineHasInlineComment`) the value starts the next line.
pub(super) fn write_between(
    name_end: u32,
    colon_end: u32,
    value_start: Option<u32>,
    f: &mut CssFormatter<'_, '_>,
) -> bool {
    let source = f.context().source_text();
    let Some(value_start) = value_start else {
        let _ = f.context().comments().take_before(colon_end);
        write!(f, text(source.slice_range(name_end, colon_end).trim_ascii()));
        return false;
    };
    let comment = f
        .context()
        .comments()
        .iter_before(value_start)
        .find(|c| c.inline && c.span.start >= colon_end)
        .copied();
    if f.options().variant == CssVariant::Less
        && let Some(comment) = comment
    {
        let head = source.slice_range(name_end, comment.span.start).trim_ascii();
        let _ = f.context().comments().take_before(comment.span.end);
        write!(f, [text(head), space(), text(source.text_for(&comment.span).trim_end())]);
        write_value_line(value_start, f);
        return head.contains('\n');
    }
    let between = source.slice_range(name_end, value_start).trim_ascii();
    let _ = f.context().comments().take_before(value_start);
    if between.starts_with("//") {
        write!(f, space());
    }
    write!(f, text(between));
    if last_line_has_inline_comment(between) {
        write_value_line(value_start, f);
    } else {
        write!(f, space());
    }
    between.contains('\n')
}

fn write_value_line(value_start: u32, f: &mut CssFormatter<'_, '_>) {
    let line = format_with(move |f: &mut CssFormatter<'_, '_>| {
        write!(f, hard_line_break());
        value::flush_value_comments(value_start, f);
    });
    write!(f, indent(&line));
}

/// Comments between a declaration's content and its `;` (`value /* c */;`), kept in place.
/// The `;` position bounds the flush, so a comment after `;` stays for the trailing-comment pass;
/// the trivia up to the `;` is the formatter's, so a source gap before it (`/* c */ ;`) is not kept.
pub(super) fn write_terminator_tail_comments(content_end: u32, f: &mut CssFormatter<'_, '_>) {
    let end = end_with_semicolon(content_end, f);
    let bound = if end > content_end { end - 1 } else { content_end };
    value::flush_trailing_value_comments(bound, f);
}

fn has_line_comment_in_interpolation(value: &str) -> bool {
    value.contains("//")
        && value.split("#{").skip(1).any(|rest| {
            rest.split_once("//").is_some_and(|(before, after)| {
                !before.contains(['}', '"', '\'']) && after.contains('\n')
            })
        })
}

/// Prints a `--prop: { a: b; c: d }` rule-block value by re-flowing the raw text:
/// one declaration per line, normalized `prop: value;` spacing.
fn write_custom_property_block<'a>(value_text: &'a str, f: &mut CssFormatter<'_, 'a>) {
    let inner = value_text.trim_end();
    let inner = &inner[1..inner.len() - 1];
    // Split on `;`, keeping a comment that follows a `;` on the SAME line
    // attached to the previous declaration (`...; /* c */`).
    let mut decls: Vec<(&str, Option<&str>)> = vec![];
    for seg in inner.split(';') {
        let (first_line, rest) = match seg.find('\n') {
            Some(idx) => (&seg[..idx], &seg[idx..]),
            None => (seg, ""),
        };
        let prefix = first_line.trim();
        if !decls.is_empty()
            && !prefix.is_empty()
            && prefix.starts_with("/*")
            && prefix.ends_with("*/")
        {
            decls.last_mut().unwrap().1 = Some(prefix);
            let remainder = rest.trim();
            if !remainder.is_empty() {
                decls.push((remainder, None));
            }
        } else {
            let t = seg.trim();
            if !t.is_empty() {
                decls.push((t, None));
            }
        }
    }
    if decls.is_empty() {
        write!(f, ["{", hard_line_break(), "}"]);
        return;
    }
    let body = format_with(move |f: &mut CssFormatter<'_, 'a>| {
        write!(f, hard_line_break());
        for (i, (decl, trailing)) in decls.iter().enumerate() {
            if i > 0 {
                write!(f, hard_line_break());
            }
            let mut decl = *decl;
            while decl.starts_with("/*") {
                let (comment, rest) = decl.split_at(block_comment_end(decl, 0));
                if rest.trim().is_empty() {
                    break;
                }
                write!(f, [text(comment), hard_line_break()]);
                decl = rest.trim_start();
            }
            // Re-flow line by line (keeps interior comments in place)
            for (j, line) in decl.lines().map(str::trim).filter(|l| !l.is_empty()).enumerate() {
                if j > 0 {
                    write!(f, hard_line_break());
                }
                // Normalize `prop : value` spacing on declaration lines:
                // split at the first colon OUTSIDE comments, keep the prop side verbatim,
                // re-space the value side tokens.
                if let Some(colon) = find_colon_outside_comments(line) {
                    let (p, v) = line.split_at(colon);
                    let v = &v[1..];
                    write!(f, [text(p.trim_end()), ":", space()]);
                    let normalized = respace_value_tokens(v.trim());
                    if normalized == v.trim() {
                        write!(f, text(v.trim()));
                    } else {
                        write!(f, text(f.allocator().alloc_str(&normalized)));
                    }
                } else {
                    write!(f, text(line));
                }
            }
            // A trailing comment-only segment gets no semicolon
            if !(i + 1 == decls.len() && decl.starts_with("/*") && decl.ends_with("*/")) {
                write!(f, ";");
            }
            if let Some(comment) = trailing {
                write!(f, [space(), text(comment)]);
            }
        }
    });
    write!(f, ["{", indent(&body), hard_line_break(), "}"]);
}

fn normalize_custom_property_braces(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut depth = 0usize;
    let mut chars = value.chars().peekable();
    let mut pending_space = false;
    while let Some(c) = chars.next() {
        if depth == 0 {
            if c == '{' {
                depth += 1;
                pending_space = false;
            }
            out.push(c);
            if c == '"' || c == '\'' {
                copy_string(c, &mut chars, &mut out);
            }
            continue;
        }
        match c {
            ' ' | '\t' | '\n' | '\r' => pending_space = true,
            '{' => {
                if pending_space && !out.ends_with('{') {
                    out.push(' ');
                }
                pending_space = false;
                depth += 1;
                out.push(c);
            }
            '}' => {
                pending_space = false;
                depth -= 1;
                out.push(c);
            }
            ':' | ',' | ';' => {
                pending_space = false;
                out.push(c);
                while chars.peek().is_some_and(char::is_ascii_whitespace) {
                    chars.next();
                }
                if chars.peek().is_some_and(|&next| next != '}') {
                    out.push(' ');
                }
            }
            _ => {
                if pending_space && !out.ends_with('{') {
                    out.push(' ');
                }
                pending_space = false;
                out.push(c);
                if c == '"' || c == '\'' {
                    copy_string(c, &mut chars, &mut out);
                }
            }
        }
    }
    out
}

fn copy_string(
    quote: char,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut String,
) {
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                out.push(escaped);
            }
        } else if c == quote {
            break;
        }
    }
}

/// First `:` outside `/* ... */` comments, or None.
fn find_colon_outside_comments(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = block_comment_end(line, i);
            continue;
        }
        if bytes[i] == b':' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Single spaces between value tokens and comments (`/* c */ #fff /* c */`).
fn respace_value_tokens(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 8);
    let bytes = v.as_bytes();
    let mut i = 0;
    let mut last_was_token = false;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i = block_comment_end(v, i);
        } else {
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !(bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*'))
            {
                i += 1;
            }
        }
        if last_was_token {
            out.push(' ');
        }
        out.push_str(&v[start..i]);
        last_was_token = true;
    }
    out
}

/// Mirrors Prettier's block printing: `{` + indented statements + `}`.
/// An empty block prints as `{\n}`.
pub(super) fn write_block<'a>(block: &SimpleBlock<'a>, f: &mut CssFormatter<'_, 'a>) {
    let block_span = block.span;
    let r_curly = block_span.end.saturating_sub(1);

    write!(f, "{");

    if block.statements.is_empty() {
        // Dangling comments inside an otherwise empty block
        let comments = f.context().comments().take_before(r_curly);
        if comments.is_empty() {
            write!(f, hard_line_break());
        } else {
            let body = format_with(|f: &mut CssFormatter<'_, 'a>| {
                write_comments(comments, false, f);
            });
            write!(f, block_indent(&body));
        }
    } else {
        let body = format_with(|f: &mut CssFormatter<'_, 'a>| {
            write_statement_sequence_bounded(block.statements, r_curly, false, f);
            let last_end = block.statements.last().map_or(block_span.start, |s| stmt_end(s, f));
            flush_trailing_inside_comments(last_end, r_curly, f);
        });
        write!(f, block_indent(&body));
    }

    write!(f, "}");
}
