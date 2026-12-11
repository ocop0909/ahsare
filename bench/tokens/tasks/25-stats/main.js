const xs = [4, 8, 15, 16, 23, 42];
const avg = Math.floor(xs.reduce((a, b) => a + b, 0) / xs.length);
console.log(`min=${Math.min(...xs)} max=${Math.max(...xs)} avg=${avg}`);
