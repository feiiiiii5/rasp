use(new (Key as new (reducer: SomeReducer<Input, Output>) => Key<Signal<Input>, Output, Input>)(reducer));
use(new (Key as K)(reducer));
use((Key as (reducer: SomeReducer<Input, Output>) => Key<Signal<Input>, Output, Input, Another>)(reducer));
