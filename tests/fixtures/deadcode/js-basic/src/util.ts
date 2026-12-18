export function used(...x: unknown[]) {
  return x;
}
export function unusedFn() {}
export const dup = 1;
export default dup;
export enum Color {
  Red,
  Green,
}
export type Unused = string;
export interface UnusedI {
  a: 1;
}
export interface Shape {
  b: 2;
}
export class K {
  m() {}
}
