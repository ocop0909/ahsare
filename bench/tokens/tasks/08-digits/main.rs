fn main() {
    let digits = 12345.to_string();
    let sum: u32 = digits.chars().map(|c| c.to_digit(10).unwrap()).sum();
    let reversed: u64 = digits.chars().rev().collect::<String>().parse().unwrap();
    println!("sum={sum} reversed={reversed}");
}
