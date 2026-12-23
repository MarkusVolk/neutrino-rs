//! Cuts a recording at its marks: `cut without|parts|several|shorten FILE`.

use nn_record::cut::{Way, cut};
use std::sync::atomic::AtomicBool;

fn main() {
    let mut words = std::env::args().skip(1);
    let way = match words.next().as_deref() {
        Some("without") => Way::Without,
        Some("parts") => Way::Parts,
        Some("several") => Way::Several,
        Some("shorten") => Way::Shorten,
        _ => panic!("without, parts, several or shorten"),
    };
    let path = words.next().expect("a file");
    println!("{:?}", cut(path.as_ref(), way, &|_| (), &AtomicBool::new(false)));
}
