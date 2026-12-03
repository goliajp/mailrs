//! Claim a scheduled or retry index entry before publishing it to the ready list.
use kevy_client::{Connection, Reply};
use std::io;

#[derive(PartialEq, Eq, Debug)]
pub enum Promotion {
    Taken,
    Changed,
    Missing,
}

fn take(
    c: &mut Connection,
    index: &[u8],
    id: &[u8],
    score: f64,
    exact: bool,
) -> io::Result<Promotion> {
    const CLAIM: &[u8] = br#"
local score = redis.call('ZSCORE', KEYS[1], ARGV[1])
if not score then return 0 end
local current, limit = tonumber(score), tonumber(ARGV[2])
if current > limit or (ARGV[3] == 'exact' and current ~= limit) then return -1 end
return redis.call('ZREM', KEYS[1], ARGV[1])"#;
    let replies = c.pipeline(|commands| {
        commands.cmd(&[
            b"EVAL",
            CLAIM,
            b"1",
            index,
            id,
            score.to_string().as_bytes(),
            if exact { b"exact" } else { b"due" },
        ]);
    })?;
    match replies.as_slice() {
        [Reply::Int(1)] => Ok(Promotion::Taken),
        [Reply::Int(-1)] => Ok(Promotion::Changed),
        [Reply::Int(0)] => Ok(Promotion::Missing),
        _ => Err(io::Error::other("could not claim outbound index entry")),
    }
}

/// Take an entry only when its current deadline has passed.
pub fn take_due(c: &mut Connection, index: &[u8], id: &[u8], now: i64) -> io::Result<Promotion> {
    take(c, index, id, now as f64, false)
}

/// Take the retry that the operator observed, preserving a subsequently changed deadline.
pub fn take_retry(c: &mut Connection, id: &[u8], score: f64) -> io::Result<Promotion> {
    take(c, super::RETRY_IDX, id, score, true)
}
