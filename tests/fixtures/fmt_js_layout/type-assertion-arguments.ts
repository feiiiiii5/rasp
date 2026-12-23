collect(<any>node, <any>{ first: (name: string) => list.push(name), second: () => {} });
collect(node, <any>{ first: (name: string) => list.push(name), second: () => {}, c: 1 });
collect(<any>node, <any>{ a: 1 });
