const squares = [];
for (let n = 1; n <= 10; n++) {
  if (n % 2 === 0) squares.push(n * n);
}
console.log(`[${squares.join(", ")}]`);
