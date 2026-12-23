class A {
  icon = <Icon />;
  static b = <Icon a="b">text</Icon>;
  c: JSX.Element = <></>;
  accessor d = <Icon />;
  e = open ? <B /> : <C />;
  f = <Icon first="aaaaaaaaaaaaaaaaaaaaaaaaaaaa" second="bbbbbbbbbbbbbbbbbbbbbbbbb" third="c" />;
}
if (<A />) b();
while (<A />) b();
do b();
while (<A />);
switch (<A />) {
  case <A />:
    b();
}
for (const a of <A />) b();
for (const a in <A />) b();
for (<A />; <A />; <A />) b();
const s = `${<A />}`;
const o = { a: <A /> };
o.a = <A />;
import(<A />);
new B(<A />);
function f(a = <A />) {
  return <A />;
}
export default <A />;
