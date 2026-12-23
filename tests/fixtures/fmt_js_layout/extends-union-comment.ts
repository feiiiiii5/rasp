type A<T> = {
  Args: keyof T extends 'A' | 'B' // first
    ? C<T> // second
    : { D: T }; // third
};
type B = T extends 'a' // c
  ? 1 : 2;
type C = keyof T extends 'a' | 'b' /* c */
  ? 1 : 2;
