const start = 27;
let n = start;
let steps = 0;
let peak = n;
while (n !== 1) {
  n = n % 2 === 0 ? n / 2 : 3 * n + 1;
  steps++;
  peak = Math.max(peak, n);
}
console.log(`${start}: ${steps} steps, peak ${peak}`);
