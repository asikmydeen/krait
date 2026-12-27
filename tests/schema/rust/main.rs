mod models;
use std::env;

fn main() {
    let args: Vec<_> = env::args().collect();
    let value = if args[1] == "QuoteRequest" {
        models::decode_QuoteRequest(&args[2]).map(|x| models::encode_QuoteRequest(&x))
    } else {
        models::decode_QuoteResponse(&args[2]).map(|x| models::encode_QuoteResponse(&x))
    };
    match value {
        Ok(json) => println!("{json}"),
        Err(error) => println!("ERR {error}"),
    }
}
