use poro_update::{verify_feed_signature, Result};
use std::{env, fs};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let (Some(feed), Some(signature), None) = (args.next(), args.next(), args.next()) else {
        return Err("usage: verify-feed <latest.json> <latest.json.sig>".into());
    };
    verify_feed_signature(&fs::read(feed)?, &fs::read(signature)?)
}
