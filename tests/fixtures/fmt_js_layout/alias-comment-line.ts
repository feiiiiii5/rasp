type A<T> = // one
  // two
  Foo<T> & { a: 1 };
type B<T> = // one
  T extends X ? 1 : 2;
type C = // one
  // two
  | "a" | "b";
type D = // one
  Foo;
type E = // one
  | "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" | "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb" | "ccc";
type F = // one
  { a: 1 };
type G = /* one */ Foo;
type H = /* one */
  Foo;
type J = /* one */ // two
  Foo;
