fn main() {
    let text = "name,qty\napple,3\npear,5\nplum,2";
    let mut total = 0;
    for line in text.lines().skip(1) {
        let (name, qty) = line.split_once(',').unwrap();
        total += qty.parse::<u32>().unwrap();
        println!("{name}: {qty}");
    }
    println!("total: {total}");
}
