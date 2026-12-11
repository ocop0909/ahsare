struct Item {
    name: &'static str,
    price: u32,
    qty: u32,
}

fn main() {
    let cart = [
        Item {
            name: "apple",
            price: 50,
            qty: 3,
        },
        Item {
            name: "bread",
            price: 225,
            qty: 1,
        },
        Item {
            name: "milk",
            price: 120,
            qty: 2,
        },
    ];
    let mut total = 0;
    for item in &cart {
        let line = item.price * item.qty;
        total += line;
        println!("{} x{} = {line}", item.name, item.qty);
    }
    println!("Total: {total}");
}
