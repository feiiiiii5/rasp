# Candidate upstream oxc patches

Fixes made in the vendored oxc formatter crates while closing Prettier gaps that are generic
enough to offer upstream. None have been sent yet.

## oxc_formatter (JS/TS)

- Line comments between a function's parameters and its body move into the body as its first
  comments, as Prettier's `handleLastFunctionParameterComments` does.
- Own-line and end-of-line comments before a class, interface, enum or module body move into the
  body (`handleClassComments`), and comments around `try`, `catch` and `finally` move into their
  blocks (`handleTryStatementComments`).
- An end-of-line comment after `=` with an object, array, template or type literal on the right
  becomes a leading comment of the right side (`handleAssignmentLikeComments`).
- Union types follow Prettier 3.10: in break-after-operator layouts the line break is outside the
  union's group, so the union stays flat on the next line when it fits.
- `export default` wraps the whole expression in parens when its leftmost node is a function or
  class expression.
- An `if` consequent without braces whose same-line line comment precedes `else` breaks the
  statement instead of swallowing `else`.
- Vue: a lone event handler statement drops its `;` unless it is a function or member expression;
  `slot-scope`, `<script setup>` and `<style vars>` values format as parameters; root bitwise-or
  chains print as filters in interpolations and bindings.

## oxc_formatter_css

- A comment between a declaration's property and its colon keeps the source text verbatim only
  when it is more than a bare `:`.
- A line comment after a comma in a value list stays on its line only when another list item
  follows.
- Brace groups inside raw custom property values get Prettier's spacing after `:`, `,` and `;`
  and no padding inside the braces.
