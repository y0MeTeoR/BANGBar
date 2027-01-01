//! Prints what the drivers find on this computer, twice: the second look has what some only tell later.
fn main() {
    for _ in 0..2 {
        let since = std::time::Instant::now();
        println!("{}\n{:?}", bar_batteries::poll(), since.elapsed());
    }
    println!("{}", bar_batteries::list());
    bar_batteries::end();
}
