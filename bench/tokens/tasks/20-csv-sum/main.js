const text = "name,qty\napple,3\npear,5\nplum,2";
let total = 0;
for (const line of text.split("\n").slice(1)) {
  const [name, qty] = line.split(",");
  total += Number(qty);
  console.log(`${name}: ${qty}`);
}
console.log(`total: ${total}`);
