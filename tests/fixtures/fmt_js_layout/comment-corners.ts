type A = B extends C | D ? // x
  1 : 2;
type A1 = B extends C | D /* y */ // x
  ? 1 : 2;
type A2 /* x */ = // y
  B;
let a: A< // y
  /* x */ B>;
a = class extends // x
  B { a() {} };
foo: /* c
 */ while (1) {}
({ b: // x
  c } = d);
a = { b: /* y */ // x
  c };
x = (a && b) // c
  || // d
  (c || d);
