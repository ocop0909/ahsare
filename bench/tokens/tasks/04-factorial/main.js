function factorial(n) {
  return n <= 1 ? 1 : n * factorial(n - 1);
}

for (const n of [10, 20]) {
  console.log(`${n}! = ${factorial(n)}`);
}
