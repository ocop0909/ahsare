fn is_prime(n: u32) -> bool {
    n >= 2 && (2..).take_while(|d| d * d <= n).all(|d| n % d != 0)
}

fn main() {
    let primes: Vec<String> = (2..100)
        .filter(|&n| is_prime(n))
        .map(|n| n.to_string())
        .collect();
    println!("{} primes: {}", primes.len(), primes.join(" "));
}
