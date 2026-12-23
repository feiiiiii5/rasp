type A = {
  a: /** One. */
    | "x"
    /** Two. */
    | "y";
  b: /** One. */
    | "x"
    | "y";
  c?: /** One. */ // two
    // three
    | "x"
    | "y";
  d: /** One. */
    | { x: 1 }
    | null;
  e: // one
    | "x"
    | "y";
  f: /** One. */
    | "x";
  g: /* one */ "x" | "y";
};
class C {
  a: // one
    | "x"
    | "y";
}
