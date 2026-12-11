const a = [
  [1, 2],
  [3, 4],
];
const b = [
  [5, 6],
  [7, 8],
];
for (const row of a) {
  const cells = b[0].map((_, j) =>
    row.reduce((sum, x, k) => sum + x * b[k][j], 0),
  );
  console.log(cells.join(" "));
}
