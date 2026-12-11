fn factorial(n: u64) -> u64 {
    if n <= 1 {
        1
    } else {
        n * factorial(n - 1)
    }
}

fn main() {
    for n in [10, 20] {
        println!("{n}! = {}", factorial(n));
    }
}
