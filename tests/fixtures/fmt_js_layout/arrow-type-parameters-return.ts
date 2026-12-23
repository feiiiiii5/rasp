foo(<Aaaaaaaaaaaaaaaaaaaaaaaaaa, Bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb, Cccccccccccccccccccc>(): Promise<Aaaaaaaa, Bbbbbbbbbbbbb> => { a(); });
foo(<Aaaaaaaaaaaaaaaaaaaaaaaaaa, Bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb, Cccccccccccccccccccc>(): void => { a(); }, b);
foo(<Aaaaaaaaaaaaaaaaaaaaaaaaaa>(): Promise<Aaaaaaaa, Bbbbbbbbbbbbbbbbbbbbbbbbbbbb, Ccccccccc, Dddddddd> => { a(); });
const useFoo = memo(<TData extends Record<string, unknown>>() => (a: string): Promise<{
  a: string; // c
  b: number;
}> => {
  x;
});
