function f() {
  const run = <SomePromiseExecutorType<Input, Output>>((resolve, reject) => {
    a();
  });
  const longerName = <SomePromiseExecutorType<Input, Output>>((resolve, reject) => {
    a();
  });
  const longerName = <SomePromiseExecutorType<Input, Output>>((resolve, reject) => other(1));
  const longerName = <SomePromiseExecutorType<Input, Output>>call(resolve, () => { return 1 });
}
