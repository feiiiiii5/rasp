use std::iter;

use oxc_ast::ast::*;
use oxc_span::GetSpan;

use crate::{
    ast_nodes::{AstNode, AstNodes},
    formatter::{Comments, JsFormatter},
};

/// This is a specialized function that checks if the current [call expression]
/// resembles a call expression usually used by a testing frameworks.
///
/// If the [call expression] matches the criteria, a different formatting is applied.
///
/// To evaluate the eligibility of a  [call expression] to be a test framework like,
/// we need to check its [callee] and its [arguments].
///
/// 1. The [callee] must contain a name or a chain of names that belongs to the
///    test frameworks, for example: `test()`, `test.only()`, etc.
/// 2. The [arguments] should be at the least 2
/// 3. The first argument has to be a string literal
/// 4. The third argument, if present, has to be a number literal
/// 5. The second argument has to be an [arrow function expression] or [function expression]
/// 6. Both function must have zero or one parameters
/// 7. No comments around the [arguments]
///
/// [call expression]: CallExpression
/// [callee]: Expression
/// [arguments]: CallExpression::arguments
/// [arrow function expression]: ArrowFunctionExpression
/// [function expression]: Function
pub fn is_test_call_expression(call: &AstNode<CallExpression<'_>>, comments: &Comments) -> bool {
    is_test_call_shape(call, comments) && !has_comment_around_arguments(call, comments)
}

/// The compact test call layout joins arguments with spaces, which breaks comment order.
fn has_comment_around_arguments(call: &CallExpression, comments: &Comments) -> bool {
    let first = call.type_arguments.as_ref().map_or(call.callee.span().end, |t| t.span.end);
    let starts = iter::once(first).chain(call.arguments.iter().map(|a| a.span().end));
    let ends = call.arguments.iter().map(|a| a.span().start).chain(iter::once(call.span.end));
    starts.zip(ends).any(|(start, end)| comments.has_any_comment_in_range(start, end))
}

fn is_test_call_shape(call: &AstNode<CallExpression<'_>>, comments: &Comments) -> bool {
    if call.optional {
        return false;
    }

    let callee = &call.callee;
    let arguments = &call.arguments;

    let mut args = arguments.iter();

    match (args.next(), args.next(), args.next()) {
        (Some(argument), None, None) if arguments.len() == 1 => {
            if is_angular_test_wrapper(call) && {
                if let AstNodes::CallExpression(call) = call.parent() {
                    is_test_call_expression(call, comments)
                } else {
                    false
                }
            } {
                return matches!(
                    argument,
                    Argument::ArrowFunctionExpression(_) | Argument::FunctionExpression(_)
                );
            }

            if is_unit_test_set_up_callee(callee) {
                return argument.as_expression().is_some_and(is_angular_test_wrapper_expression);
            }

            false
        }

        // it("description", ..)
        (Some(first), Some(second), third)
            if arguments.len() <= 3
                && matches!(first, Argument::StringLiteral(_) | Argument::TemplateLiteral(_))
                && contains_a_test_pattern(callee) =>
        {
            // it('name', callback, duration)
            if !matches!(third, None | Some(Argument::NumericLiteral(_))) {
                return false;
            }

            if second.as_expression().is_some_and(is_angular_test_wrapper_expression) {
                return true;
            }

            let (parameter_count, has_block_body) = match second {
                Argument::FunctionExpression(function) => (
                    function.params.parameters_count() + usize::from(function.this_param.is_some()),
                    true,
                ),
                Argument::ArrowFunctionExpression(arrow) => {
                    (arrow.params.parameters_count(), !arrow.is_expression())
                }
                _ => return false,
            };

            arguments.len() == 2 || (parameter_count <= 1 && has_block_body)
        }
        _ => false,
    }
}

/// Note: `inject` is used in AngularJS 1.x, `async` and `fakeAsync` in
/// Angular 2+, although `async` is deprecated and replaced by `waitForAsync`
/// since Angular 12.
///
/// example: <https://docs.angularjs.org/guide/unit-testing#using-beforeall->
///
/// @param {CallExpression} node
/// @returns {boolean}
///
fn is_angular_test_wrapper_expression(expression: &Expression) -> bool {
    matches!(expression, Expression::CallExpression(call) if is_angular_test_wrapper(call))
}

pub fn is_angular_test_wrapper(call: &CallExpression) -> bool {
    matches!(&call.callee,
        Expression::Identifier(ident) if
        matches!(ident.name.as_str(), "async" | "inject" | "fakeAsync" | "waitForAsync")
    )
}

/// Tests if the callee is a `beforeEach`, `beforeAll`, `afterEach` or `afterAll` identifier
/// that is commonly used in test frameworks.
fn is_unit_test_set_up_callee(callee: &Expression) -> bool {
    matches!(callee, Expression::Identifier(ident) if {
        matches!(ident.name.as_str(), "beforeEach" | "beforeAll" | "afterEach" | "afterAll")
    })
}

/// Iterator that returns the callee names in "top down order".
///
/// # Examples
///
/// Some:
///
/// ```javascript
/// it.only() -> [`only`, `it`];
/// describe.skip() -> [`skip`, `describe`];
/// ```
///
/// None:
///
/// ```javascript
/// it().only();
/// describe().skip();
/// ```
///
/// Same as <https://github.com/biomejs/biome/blob/4a5ef84930344ae54f3877da36888a954711f4a6/crates/biome_js_syntax/src/expr_ext.rs#L1402-L1438>.
pub fn callee_name_iterator<'b>(expr: &'b Expression<'_>) -> Option<impl Iterator<Item = &'b str>> {
    let mut names = [Option::None; 5];
    let mut current = Some(expr);

    for index in 0..5 {
        match current {
            Some(Expression::Identifier(ident)) => {
                names[index] = Some(ident.name.as_str());
                return Some(names.into_iter().rev().flatten());
            }
            Some(Expression::StaticMemberExpression(member)) => {
                current = Some(&member.object);
                names[index] = Some(member.property.name.as_str());
            }
            _ => break,
        }
    }

    None
}

pub fn contains_a_test_pattern(expr: &Expression<'_>) -> bool {
    let Some(mut names) = callee_name_iterator(expr) else { return false };

    let matched = match names.next() {
        Some("it" | "describe") => matches!(names.next(), None | Some("only" | "skip")),
        Some("test") => match names.next() {
            None | Some("only" | "skip" | "fixme" | "step") => true,
            Some("describe") => match names.next() {
                None | Some("only" | "skip" | "fixme") => true,
                Some("parallel" | "serial") => matches!(names.next(), None | Some("only")),
                _ => false,
            },
            _ => false,
        },
        Some("skip" | "xit" | "xdescribe" | "xtest" | "fit" | "fdescribe" | "ftest") => true,
        _ => false,
    };
    matched && names.next().is_none()
}

pub fn is_test_each_pattern(expr: &Expression<'_>) -> bool {
    let Some(mut names) = callee_name_iterator(expr) else {
        return false;
    };
    let triggers = matches!(
        names.next(),
        Some(
            "describe"
                | "it"
                | "test"
                | "xdescribe"
                | "xit"
                | "xtest"
                | "fdescribe"
                | "fit"
                | "ftest"
        )
    );
    let each = match names.next() {
        Some("each") => true,
        Some("only" | "skip") => names.next() == Some("each"),
        _ => false,
    };
    triggers && each && names.next().is_none()
}

/// The first byte of the token right after a call's callee: `?.`, `<` or `(`.
pub fn callee_opener(call: &CallExpression<'_>) -> u8 {
    if call.optional {
        b'?'
    } else if call.type_arguments.is_some() {
        b'<'
    } else {
        b'('
    }
}

pub fn comments_kept_by_callee<'a>(
    call: &CallExpression<'_>,
    f: &JsFormatter<'_, 'a>,
) -> &'a [Comment] {
    let comments = f.context().comments();
    let before_opener =
        comments.comments_before_character(call.callee.span().end, callee_opener(call));
    let Some(argument) = call.arguments.first().filter(|_| call.type_arguments.is_none()) else {
        return before_opener;
    };
    comments_kept_before_argument(before_opener, argument.span().start, call.optional, f)
}

pub fn comments_kept_before_argument<'a>(
    before_opener: &'a [Comment],
    argument_start: u32,
    is_optional: bool,
    f: &JsFormatter<'_, 'a>,
) -> &'a [Comment] {
    let comments = f.context().comments();
    if before_opener.iter().any(|comment| comments.is_type_cast_comment(comment)) {
        return before_opener;
    }
    let same_line_count =
        before_opener.iter().take_while(|comment| !comment.preceded_by_newline()).count();
    let same_line = &before_opener[..same_line_count];
    if is_optional || same_line.last().is_none_or(Comment::is_line) {
        return same_line;
    }
    let breaks_before_argument =
        comments.comments_before(argument_start)[same_line_count..].iter().any(|comment| {
            comment.is_line() || (comment.preceded_by_newline() && comment.followed_by_newline())
        });
    if breaks_before_argument { same_line } else { &[] }
}
