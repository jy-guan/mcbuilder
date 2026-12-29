# The local server

`mcb serve <project>` starts a server for one project and prints its address. It is what the
web app talks to. It gives the same results as `mcb run` and `mcb options` for the same settings.

| Option | Meaning |
|---|---|
| `--port N` | Default 8420. With 0, any free port. A port in use is an error |
| `--threads N` | Threads for each job. Default: one for each processor |

The project does not have to be valid when the server starts: its errors are shown until they
are fixed. The files are read again for every request that needs them, so there is nothing to
restart after an edit.

## Access

The server listens on 127.0.0.1 only, and it has no password. So that a web page you visit
cannot use it:

- `Host` must be `127.0.0.1` or `localhost`, with the server's port.
- `Origin`, if sent, must be `http://` followed by that `Host`.
- A request with a body must have the type `application/json`.

Anything else is refused, with status 403 for the first two and 415 for the last.

## The web app

`GET /` returns the app if it was built before the program was; otherwise a note that says how
to build it. Its files are part of the program, so nothing is read from disk.

```sh
cd web && npm ci && npm run build   # writes web/dist
cargo build --release               # puts web/dist into the program
```

The app may load only its own files, and no page may show it in a frame.

To work on the app itself, run `mcb serve` on the default port and `npm run dev` in `web`. The
development server passes `/api` on. It presents its own page's requests as the server's own,
and leaves a foreign `Origin` as it is, so that it is still refused.

The TypeScript types of everything below, in `web/src/api/types.ts`, are generated from the Rust
ones. A test fails when they are out of date, and says how to update them.

## Requests

Everything under `/api` is JSON, and never cached. An error has a `message` and, if the project has mistakes, `errors`: a
list of `{ file, path, line, message }`, where `line` can be `null`. A request that cannot be
read has status 422, an unknown address 404, and one that does not allow the method 405.

### `GET /api/project`

Status 200 even if the project has mistakes, so that they can be shown.

```yaml
fingerprint: 9f3c01d2a4b56e78  # changes when the contents of any project file change
name: Tower                    # null if there is none, or if mistakes hide it
errors: []                     # if there are any, the lists below are empty
policies: [big_spender, combo_seeker, random]
metrics: [{ metric: floor_reached, at: run_end }]
graphs: [fight, shop]          # those that a tree can unfold: all but the start graph
combos:                        # null if the project has no `combos` block
  measure: win                 # the one used if a job names none
  measures: [win, floor_reached, gold_left, final_margin]   # those that can be used
```

### `POST /api/jobs`

Starts a job and returns it, with status 201. Only `kind` is required:

```yaml
kind: run            # or options, combos, or tree
policies: [random]   # all of them if left out or empty
seed: 1              # up to 9007199254740991, the largest whole number a browser keeps exact
campaign: 1
runs: 100000
screen: 2000         # this and the next two only for combos
top: 10
measure: win
unfold: [shop]       # only for trees: the graphs whose steps are shown
```

Combos and trees have no campaigns, so `campaign` can only be 1 for them. `unfold` with another kind, or with a graph that the project does not have, has status 422. The defaults and the rounding of `runs` are those of the command that `kind` names. Status 422 means that
the request or the project has a mistake, and 409 that another job is running: a job uses
every core, so there is only one at a time.

### `GET /api/jobs/<id>`

```yaml
id: 3
fingerprint: 9f3c01d2a4b56e78   # of the files that the job used
request: { kind: run, policies: [random], seed: 1, campaign: 1, runs: 100000 }  # as used, with `runs` rounded up
state: running                  # running, done, failed or cancelled
done: 20480                     # runs so far, over all policies; not those that try options, but all that combos play
total: 100000
seconds: 0.02                   # so far, or in all
message: null                   # why it failed; after a panic in a module, only what it said
report: null                    # when done, exactly what the command prints with `--json`
```

The `request` of a tree has `unfold` as well. Its report is `{ info, root }`: what the tree is
of, as in `mcb tree --json`, and its start, opened, in the form that
[opening a node](#post-apijobsidopen) gives. Unlike the command, it has no nodes below the start.

A result is out of date if its `fingerprint` is not that of the project.

### `GET /api/jobs`

A list of all jobs, newest first, without `report`. The server keeps the last 20 in memory, and
forgets everything when it stops.

### `DELETE /api/jobs/<id>`

Cancels a job if it is running, and returns it. The answer comes once it has stopped, after
the runs being played, so another can be started at once. Its results are lost. A job that
has ended is returned unchanged.

### `POST /api/jobs/<id>/open`

Opens a node of the tree of a job:

```yaml
path:                                      # from the start; empty for the start itself
  - { node: climb.fight, way: cleared }
  - { node: climb.at_top, way: between }
```

The path is that of `mcb tree --open`, with the steps that every run begins with. Unknown fields
are refused. The answer, with status 200, is the node: `path`, `chain` (at the start only),
`policies`, `children`, `others` and `gaps`, as in [`mcb tree`](RESULTS.md#the-tree). A step of a
folded call also has `graph`, the one that unfolding would show.

| Status | When |
|---|---|
| 404 | There is no such job |
| 422 | The request cannot be read; the job is not a tree; a path names a node that there is not; or no run takes the path, when `taken` is the longest beginning of it that runs do take, as a list of steps |
| 409 | The job is still running |
| 410 | The job did not finish, or its tree is no longer kept |
| 500 | A run failed, or a module panicked, with its message |

Only the tree of the newest tree job that finished is kept, so that there is at most one in
memory: once another has finished, opening a node of an earlier one has status 410. Jobs of other
kinds, and trees that fail or are cancelled, leave it. Nodes are opened one at a time over the
whole server; a request waits its turn.
