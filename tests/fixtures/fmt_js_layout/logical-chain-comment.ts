if (
  !a.x && b.x || // one
  a.x && !b.x || // two
  (!a.x || !b.isActive(a.x)) // three
) {}
if (a && // one
  b && // two
  (c && d) && // three
  (e && f) // four
) {}
const w = a || // one
  (b || c) // two
