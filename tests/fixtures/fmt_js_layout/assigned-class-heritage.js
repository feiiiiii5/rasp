Shape = class extends Base.extend({
  changed: observer("a", function () { b++; }),
}) { a() {} };
Shape = class extends Base.extend({ a: 1 }) { a() {} };
Shape = class extends Base.Inner { a() {} };
module.exports.ShapeWithALongName = class extends namespaceWithALongName.InnerClassWithALongName {
  a() {}
};
class Circle extends Base.extend({
  changed: observer("a", function () { b++; }),
}) { a() {} }
