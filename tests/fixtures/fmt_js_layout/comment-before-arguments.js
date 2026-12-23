(function a() { b(); }) /* c */ (1);
(function a() { b(); } /* c */) /* d */ (1);
(function a() { b(); }) /* c */ /* d */ (1, 2);
(function a() { b(); })/* c */({ d: [function () { e(); }, {}], f: [function () { g(); }, {}] }, {}, [8]);
(function a() { b(); })?. /* c */ (1);
(function a() { b(); }) /* c */ ?.(1);
(function a() { b(); }) /* c */ ();
(function a() { b(); }) // c
(1);
(function a() { b(); }) /* c */
(1);
(function a() { b(); }) // c
/* d */
(1);
(function a() { b(); }) /* c */ ( // d
1);
(function a() { b(); }) /* c */ (/* d */ 1);
(/* c */ function a() { b(); }) /* d */ (1);
(() => { b(); }) /* c */ (1);
(async () => 1) /* c */ (1);
x = (function a() { b(); }) /* c */ (1);
!(function a() { b(); }) /* c */ (1);
new (function a() { b(); }) /* c */ (1);
(function a() { b(); }) /* c */ `d`;
(function a() { b(); }) // c
`d`;
