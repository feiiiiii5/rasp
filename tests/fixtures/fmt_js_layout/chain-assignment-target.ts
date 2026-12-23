list.nodes.find((n) => n.nodeId === "Gate").inputs.find((item) => item.key === "request_url").value = `${c.fixture.address}/count`;
list.nodes.find((n) => n.nodeId === "Gate").inputs.find((item) => item.key === "request_url").enabled = true;
list.nodes.find((n) => n.nodeId === "Gate").value = `${c.fixture.address}/a_longer_text_that_does_not_fit`;
list.find((n) => n.nodeId === "Gate").value = `${c.fixture.address}`;
create({ first: 1, second: 2, third: 3, fourth: 4 }, (item) => item.key === "request").value = `${c}`;
[a.b.find((item) => item.key === "request_url_name").c, d.e.find((item) => item.key).f] = 1;
