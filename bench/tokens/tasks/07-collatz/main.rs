fn main() {
    let start: u64 = 27;
    let (mut n, mut steps, mut peak) = (start, 0, start);
    while n != 1 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
        steps += 1;
        peak = peak.max(n);
    }
    println!("{start}: {steps} steps, peak {peak}");
}
