-- Keep the ordering and its snapshot fields on the same Kevy shard.
local key, state = KEYS[1], ARGV[1]
local keep, ttl = tonumber(ARGV[3]), tonumber(ARGV[4])
local order = {state}
local previous = redis.call('HGET', key, 'order') or ''
for id in string.gmatch(previous, '[0-9a-f]+') do
    if id ~= state then
        if #order < keep then
            table.insert(order, id)
        else
            redis.call('HDEL', key, id)
        end
    end
end
redis.call('HSET', key, state, ARGV[2], 'order', table.concat(order, '\n'))
redis.call('HEXPIRE', key, ttl, 'FIELDS', 1, state)
redis.call('EXPIRE', key, ttl)
return 1
