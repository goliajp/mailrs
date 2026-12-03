//! Commit an enrollment change against the factor that authorized it.
use kevy_client::{Connection, Reply};
use std::io;

pub(super) enum Change<'a> {
    Prepare { secret: &'a str, hashes: &'a str },
    Enable(&'a str),
    Disable(&'a str),
}

impl Change<'_> {
    pub(super) fn commit(&self, db: &mut Connection, key: &[u8]) -> io::Result<bool> {
        if let Connection::Embedded(store) = db {
            return Ok(store.atomic_all_shards(|ctx| {
                let enabled = ctx.hget(key, b"enabled")?;
                let inactive = matches!(enabled.as_deref(), None | Some(b"0"));
                match self {
                    Self::Prepare { secret, hashes } if inactive => {
                        ctx.hset(
                            key,
                            &[
                                (b"secret", secret.as_bytes()),
                                (b"enabled", b"0"),
                                (super::totp_util::RECOVERY_HASHES, hashes.as_bytes()),
                            ],
                        )?;
                        ctx.hdel(key, &[b"recovery_codes"])?;
                    }
                    Self::Enable(secret)
                        if inactive
                            && ctx.hget(key, b"secret")?.as_deref() == Some(secret.as_bytes()) =>
                    {
                        ctx.hset(key, &[(b"enabled", b"1")])?;
                    }
                    Self::Disable(secret)
                        if enabled.as_deref() == Some(b"1")
                            && ctx.hget(key, b"secret")?.as_deref() == Some(secret.as_bytes()) =>
                    {
                        ctx.del(&[key]);
                    }
                    _ => return Ok(false),
                }
                Ok(true)
            })?);
        }
        let (operation, secret, hashes) = match self {
            Self::Prepare { secret, hashes } => ("prepare", *secret, *hashes),
            Self::Enable(secret) => ("enable", *secret, ""),
            Self::Disable(secret) => ("disable", *secret, ""),
        };
        const CHANGE: &[u8] = br#"
local state = redis.call('HGET', KEYS[1], 'enabled') or '0'
if ARGV[1] == 'prepare' then
    if state ~= '0' then return 0 end
    redis.call('HSET', KEYS[1], 'enabled', '0', 'secret', ARGV[2], 'recovery_hashes', ARGV[3])
    redis.call('HDEL', KEYS[1], 'recovery_codes')
else
    if redis.call('HGET', KEYS[1], 'secret') ~= ARGV[2] then return 0 end
    if ARGV[1] == 'enable' and state == '0' then
        redis.call('HSET', KEYS[1], 'enabled', '1')
    elseif ARGV[1] == 'disable' and state == '1' then
        redis.call('DEL', KEYS[1])
    else return 0 end
end
return 1
"#;
        let replies = db.pipeline(|p| {
            p.cmd(&[
                b"EVAL",
                CHANGE,
                b"1",
                key,
                operation.as_bytes(),
                secret.as_bytes(),
                hashes.as_bytes(),
            ]);
        })?;
        match replies.as_slice() {
            [Reply::Int(1)] => Ok(true),
            [Reply::Int(0)] => Ok(false),
            _ => Err(io::Error::other(
                "could not commit authenticator enrollment",
            )),
        }
    }
}
