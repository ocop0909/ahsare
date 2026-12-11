const cart = [
  { name: "apple", price: 50, qty: 3 },
  { name: "bread", price: 225, qty: 1 },
  { name: "milk", price: 120, qty: 2 },
];
let total = 0;
for (const item of cart) {
  const line = item.price * item.qty;
  total += line;
  console.log(`${item.name} x${item.qty} = ${line}`);
}
console.log(`Total: ${total}`);
