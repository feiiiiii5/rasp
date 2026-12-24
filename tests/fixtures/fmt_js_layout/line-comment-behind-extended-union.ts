type A<T> = T extends "a" | "b"
  ? // c
    E
  : F;
type B = T extends C | D // x
  ? E : F;
type G = T extends C | D
  // c
  ? E : F;
