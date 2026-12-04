use mimalloc::MiMalloc;

// mimalloc: lower fragmentation and faster than musl's malloc on the phone.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() {
    println!("rpbot {}", env!("CARGO_PKG_VERSION"));
}
