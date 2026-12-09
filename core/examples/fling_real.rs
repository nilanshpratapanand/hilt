//! Manual check against saved real pages:
//! cargo run -p hilt-core --example fling_real -- <all-trainers.html> <trainer-page.html> [game name...]
use hilt_core::trainers::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let index = parse_index(&std::fs::read_to_string(&a[0]).unwrap());
    println!("index entries: {}", index.len());
    let page = parse_page(&std::fs::read_to_string(&a[1]).unwrap());
    println!("options: {}", page.options.len());
    for o in page.options.iter().take(40) {
        println!("  {:<14} {}{}", o.key, o.name, o.help.as_ref().map(|h| format!("  ({h})")).unwrap_or_default());
    }
    for r in &page.releases {
        println!("  {} | {} | {} | {}", r.date, r.size, r.name, r.url);
    }
    for name in &a[2..] {
        println!("match {:?} -> {:?}", name, best_match(name, &index).map(|e| &e.title));
    }
}
