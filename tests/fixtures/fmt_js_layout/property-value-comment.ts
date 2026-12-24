const a = {
  // one
  "a b": "c",
  "a longer property name that has a comment on the same line": // two
    "a longer value that does not fit on the line of the name",
  text: // three
    `
    a
  `,
  b: /* four */
    1,
  c: /* five */ 1,
  d: 1, // six
  e:
    // seven
    1,
  f /* eight */: 1,
  g: // nine
    // ten
    1,
  // eleven
  [h]: // twelve
    { a: 1 },
};
const {
  a: // one
    b,
  c,
} = d;
