export function total(prices: number[]): number {
  debugger;
  let sum = 0;
  for (const price of prices) {
    sum += price;
  }
  return sum;
}
