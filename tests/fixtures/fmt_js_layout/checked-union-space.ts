type A<T> = (T | undefined extends T // note
  ? B
  : C) & D;
type E<T> = (T | undefined extends T ? B : C) & D;
type F<T> = T | undefined extends T ? B : C;
type G<T> = T | undefined extends T // note
  ? B : C;
type H<T> = Box<T | undefined extends T // note
  ? B : C>;
type I<T> = (T | SomeLongTypeNameNumberOne | SomeLongTypeNameNumberTwo | SomeLongTypeName3 extends T ? B : C)[];
