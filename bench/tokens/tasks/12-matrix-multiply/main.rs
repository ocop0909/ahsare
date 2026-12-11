fn main() {
    let a = [[1, 2], [3, 4]];
    let b = [[5, 6], [7, 8]];
    for row in &a {
        let cells: Vec<String> = (0..2)
            .map(|j| (0..2).map(|k| row[k] * b[k][j]).sum::<i32>().to_string())
            .collect();
        println!("{}", cells.join(" "));
    }
}
