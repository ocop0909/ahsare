for (const [a, b] of [
  [10, 2],
  [5, 0],
  [9, 3],
]) {
  const result = b === 0 ? "error: division by zero" : Math.trunc(a / b);
  console.log(`${a} / ${b} = ${result}`);
}
