#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const TEMPLATE: &str = "const a = css`
  ${mixin};
  .a,.b>.c { color:red }
  color: ${x};
  .a,.b>.c { color:red }
`;
const b = keyframes`
  from,20%{ a:b } ${p}%{ c:d } 0%,${q}% { e:f }
`;
const d = css`
  width:calc(100% - ${w}%);
  margin:calc(${a}% + ${b}%/2) ${c}% !important;
  .a>.b{ left:max(${d}%,1px) }
`;
const c = css`
  @keyframes x { ${p}%{ a:b } 0%,${q}%{ c:d } }
`;
";

#[test]
fn selectors_after_a_placeholder_statement_are_formatted() {
    assert_matches_prettier("input.ts", TEMPLATE);
}
