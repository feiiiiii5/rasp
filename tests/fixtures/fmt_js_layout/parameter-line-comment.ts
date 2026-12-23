export function a( // one
  first: Record<string, any>,
  second: Iterable<string>,
  third: SomeOtherType,
): Record<string, any> {
  return 1;
}
function b( // one
  // two
  a: A,
) {}
const c = ( // one
  a: A, b) => {};
class K {
  constructor( // one
    private a: A) {}
}
