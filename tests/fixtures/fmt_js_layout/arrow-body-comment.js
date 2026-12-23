a = (b) => /* istanbul ignore next */ { c(); };
a = (b) => /* c */ { };
a = (b) => // c
{ d(); };
a = (b) =>
  // c
  { d(); };
a = (b) =>
  /* c */
  { /* d */ };
a = (b) => (c) => /* c */ { d(); };
a = (b) => (c) => // c
{ d(); };
useEffect(() => /* c */ { d(); }, []);
