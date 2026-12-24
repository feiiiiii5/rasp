export const load = memoize(1)((values: Options): {
  included: Tag[]; excluded: Tag[] } => {
  return 1;
});
export const load = memoize(1)((values: SomeOptions): { included: Tag[]; excluded: Tag[] } => {
  return 1;
});
const load = memoize(1)(({
  a, b }: Options): { included: Tag[]; excluded: Tag[] } => {
  return 1;
});
