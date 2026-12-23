const a = () => ({ a: 1 }.b || 2)();
({}.toString.call(foo) && a) || (b && c);
/** @type {A} */ ({ a: 1 }).foo();
const b = () => /** @type {A} */ ({ a: 1 });
