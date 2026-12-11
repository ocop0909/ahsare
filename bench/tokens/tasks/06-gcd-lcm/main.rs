fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn main() {
    for (a, b) in [(12, 18), (21, 6), (17, 5)] {
        let g = gcd(a, b);
        println!("gcd({a}, {b}) = {g}, lcm = {}", a * b / g);
    }
}
