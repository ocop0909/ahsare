function binarySearch(xs, target) {
  let lo = 0;
  let hi = xs.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (xs[mid] === target) return mid;
    if (xs[mid] < target) lo = mid + 1;
    else hi = mid - 1;
  }
  return -1;
}

const xs = [1, 3, 5, 7, 9, 11, 13];
for (const target of [7, 4]) {
  console.log(`${target} -> ${binarySearch(xs, target)}`);
}
