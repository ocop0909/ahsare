function gcd(a, b) {
  return b === 0 ? a : gcd(b, a % b);
}

for (const [a, b] of [
  [12, 18],
  [21, 6],
  [17, 5],
]) {
  const g = gcd(a, b);
  console.log(`gcd(${a}, ${b}) = ${g}, lcm = ${(a * b) / g}`);
}
