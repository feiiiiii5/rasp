#![cfg(feature = "js")]

#[path = "support/prettier.rs"]
mod prettier;

use prettier::assert_matches_prettier;

const JS: &str = "const a = css`
  ${A}:hover,
  ${B}:focus {
    top: 0;
  }
  &.${A},
  &.${B} {
    top: 0;
  }
  a ${A},
  b {
    top: 0;
  }
  b,
  ${A}   >
  c {
    top: 0;
  }
  a.${A} .b,
  c.${B},
  d {
    top: 0;
  }
  a ${A}:not(.x),
  b {
    top: 0;
  }
  a ${A}:hover ${B}:focus ${A}:hover ${B}:focus ${A}:hover ${B}:focus ${A}:hover ${B} {
    top: 0;
  }
  .${A} .aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa,
  .bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb .${cccccccccccccccccccc},
  .bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb .${cccccccccccccccccccc} {
    top: 0;
  }
  x {
          ${A}-row > div,
            .b ${A}-row > div {
      top: 0;
    }
          ${A}-row >
     div  ,
  .c    .d {
      top: 0;
    }
    ${A}
      .x,
    ${A} .y {
      top: 0;
    }
    ${A}:hover &,
    ${A}:focus   & {
      top: 0;
    }
    ${A}-x h4,
    > ${A}-x,
    ${B}-y a {
      top: 0;
    }
  }
  & input:invalid:not(:disabled):not(:checked)
      ~ .${classes.controlIndicatorOfTheRadioButton} {
    color: red;
  }
  input[type=\"radio\"]:hover:not(:disabled) + span${\".\" + shortName}::before {
    color: red;
  }
  input[type=\"radio\"]:hover:not(:disabled) + span
    + span${\".\" + radioDotClassNameOfTheButton}::before {
    color: red;
  }
  a[href=\"b\"]
    ${b}:hover,
  a:not(.b)   > a[c]:focus-within ${d} {
    color: red;
  }
`;
";

#[test]
fn selectors_with_placeholders_break_like_prettier() {
    assert_matches_prettier("styles.js", JS);
}
