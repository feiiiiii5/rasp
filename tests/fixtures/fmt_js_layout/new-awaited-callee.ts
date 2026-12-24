new (await a())();
new (await load<A>("./a/very/long/path/to/some/module/that/does/not/fit/on/one/line.js"))();
new (await load("./a/very/long/path/to/some/module/that/does/not/fit/on/one/line.js"))(1);
b = { c: new (await d.load("./a/very/long/path/to/some/module/that/does/not/fit/on/a/line.js"))() };
(await load("./a/very/long/path/to/some/module/that/does/not/fit/on/one/single/line.js"))();
(await load("./a/very/long/path/to/some/module/that/does/not/fit/on/one/single/line.js")).e;
