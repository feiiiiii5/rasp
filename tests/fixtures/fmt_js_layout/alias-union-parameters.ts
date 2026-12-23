export type SomeAccessorColumns<TData extends SomeRowData, TValue = unknown1> =
  | SomeAccessorFnColumns<TData, TValue>
  | SomeAccessorKeyColumns<TData, TValue>;
export type SomeAccessorColumnDef<TData extends SomeRowData, TValue = unknown> =
  | SomeAccessorFnColumns<TData, TValue>
  | SomeAccessorKeyColumns<TData, TValue>;
export type SomeAccessorColumnDefs<TData extends SomeRowData, TValue = unknown1> =
  | SomeAccessorFnColumns<TData, TValue>
  | SomeAccessorKeyColumns<TData, TValue>;
