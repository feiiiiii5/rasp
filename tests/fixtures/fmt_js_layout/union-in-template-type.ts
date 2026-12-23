export type Filter = `${
  | SomeFilterEnumeration.FIRST_VALUE_OF_ALL
  | SomeFilterEnumeration.SECOND_VALUE_OF_ALL
  | SomeFilterEnumeration.THIRD}`;
export type Short = `${
  | A
  | B}`;
let x: `a-${
  | SomeFilterEnumeration.FIRST_VALUE_OF_ALL
  | SomeFilterEnumeration.SECOND_VALUE_OF_ALL
  | SomeFilterEnumeration.THIRD}-b` = 1;
