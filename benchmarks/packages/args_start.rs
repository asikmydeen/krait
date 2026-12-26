// The crate clap.
use clap::Parser;

/// Makes pictures smaller
#[derive(Parser)]
struct Resize {
    /// the new width
    #[arg(short, long, value_name = "PIXELS", default_value_t = 800)]
    width: i64,
    /// where to write them
    #[arg(short, long, value_name = "DIR", default_value = ".")]
    out: String,
    /// say what is done
    #[arg(short, long)]
    verbose: bool,
    /// the picture
    file: String,
    /// more pictures
    more: Vec<String>,
}

fn main() {
    let a = Resize::parse();
    println!("{} {} {} {} {}", a.width, a.out, a.verbose, a.file, a.more.join(","));
}
