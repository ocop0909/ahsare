let a = 0;
let b = 1;
for (let i = 0; i < 12; i++) {
  console.log(a);
  [a, b] = [b, a + b];
}
