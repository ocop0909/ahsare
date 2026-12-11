fn main() {
    let xs = [1, 3, 5, 7, 9, 11, 13];
    for target in [7, 4] {
        let index = xs.binary_search(&target).map_or(-1, |i| i as i64);
        println!("{target} -> {index}");
    }
}
