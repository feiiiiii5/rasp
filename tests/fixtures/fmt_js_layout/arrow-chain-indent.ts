let element = ((handle: {
    props: SomePropsType;
    update(): Promise<StopSignal>;
  }) => () => add(hostType, handle.props, null)) as SomeMixinElementType;
let element = ((handle: { props: SomePropsType }) => () => add(hostType, handle)) as Type;
const element = create(
  (
    props: SomeLongPropsType,
    { slots }: SetupContext<GridEmits, SlotsType<GridSlots>>,
  ) =>
    () =>
      render("div", [props.title, slots.children?.()]),
  { props: ["title"] },
);
const element = new Element((props: SomeLongPropsType, { slots }: SetupContext<GridEmits>) => () => render(props));
const element = fallback || ((props: SomeLongPropsType, { slots }: SetupContext<GridEmits>) => () => render(props));
export default (props: SomeLongPropsType, { slots }: SetupContext<GridEmits, SlotsType>) => () => render(props);
const elements = [(props: SomeLongPropsType, { slots }: SetupContext<GridEmits, SlotsType>) => () => render(props)];
const elements = { a: (props: SomeLongPropsType, { slots }: SetupContext<GridEmits, SlotsType>) => () => render(props) };
