type A = { a: string } & (
  | /**
     * One.
     **/ {
      a: 1;
    }
    /**
     * Two.
     **/
  | { b: 1 }
  /** Three. */
  | { c: 1 }
);
type B =
  | /* one */ C
  // two
  | D
  // three
  | E;
type F =
  | C |
  // one
  /* two */ D
  // three
  | E;
