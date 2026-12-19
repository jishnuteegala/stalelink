# Verdict cache

Cache inspects and clears the SQLite verdict cache that stores HTTP check
results between runs, so repeated scans skip already-checked URLs inside
their TTL window.

## Sub-features

- `cache-stats` reports `hits`, `misses`, `entries`, and `size` for the
  cache.
- `cache-clear` deletes the cached verdicts.
- `cache-effect` makes a second scan avoid re-probing already-checked URLs.

## How to get to it (user POV)

- Run `stalelink cache stats` to inspect.
- Run `stalelink cache clear` to empty.

## Driving it with the shell

Preconditions:

- Doctor passed; `STALELINK_CACHE_DIR` points at `scratch/cache` so the drive
  exercises a throwaway cache, never the platform one.
- Scratch HTTP server running per `Helpers`; port is in `scratch/port.txt`.
- A fixture with at least one HTTP URL against the scratch server.

- **Populate.** Run `stalelink scan scratch/docs` (no `--no-cache`) so
  verdicts are written into `scratch/cache/verdicts.sqlite3`.
- **Stats.** Run `stalelink cache stats`. stdout reports `hits`, `misses`,
  `entries`, and `size` counters only - it never prints the cache location;
  the dir under test is the one `STALELINK_CACHE_DIR` names.
- **Effect.** Rescan the same fixture; the run completes without re-probing
  the scratch server. The documented helper server does not log requests, so
  the observable proof is `cache stats`: `hits` climbs while `entries` and
  `misses` stay flat between the two scans.
- **Clear.** Run `stalelink cache clear`, then `stalelink cache stats`.
  Stats reports `entries: 0` with `hits: 0` and `misses: 0`; `size` stays
  nonzero because stats re-creates the empty database - assert on the
  counters, not size. A third scan re-probes the server.

## Gotchas

- Forgetting `STALELINK_CACHE_DIR` makes `stats`/`clear` operate on a cache
  chosen by precedence `STALELINK_CACHE_DIR` > `cache.dir` from a
  `stalelink.toml` in cwd (cache commands resolve config from the literal
  path `.`, so only `./stalelink.toml` is found - no ancestor walk) > the
  real platform cache; set it before any cache drive.
- The default TTL is 24h; `--cache-ttl` takes humantime strings (`30m`,
  `12h`, `7d`) and an invalid value is a usage error (exit 2).
- `--no-cache` bypasses both read and write, so a drive launched with it
  never populates the cache even when the cache feature itself is under test.
- `--refresh` ignores reads but still writes; it is not a substitute for a
  cold cache.
- TTL filtering (`--cache-ttl`, `STALELINK_CACHE_TTL`) can make entries look
  absent while they still exist on disk.
