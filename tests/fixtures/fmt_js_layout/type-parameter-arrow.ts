fixture.instantiation.stub(ISomeInputService, "createPicker", <T extends ISomePickItem>() => {
  a();
});
fixture.instantiation.stub(ISomeInputService, "createPicker", <T extends IPick>(item: T) => {
  a();
});
