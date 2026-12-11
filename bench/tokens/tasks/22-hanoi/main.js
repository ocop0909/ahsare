function hanoi(n, src, dst, via) {
  if (n === 0) return;
  hanoi(n - 1, src, via, dst);
  console.log(`Move disk ${n} from ${src} to ${dst}`);
  hanoi(n - 1, via, dst, src);
}

hanoi(3, "A", "C", "B");
