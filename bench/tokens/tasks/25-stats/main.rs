fn main() {
    let xs = [4, 8, 15, 16, 23, 42];
    let min = xs.iter().min().unwrap();
    let max = xs.iter().max().unwrap();
    let avg = xs.iter().sum::<i32>() / xs.len() as i32;
    println!("min={min} max={max} avg={avg}");
}
