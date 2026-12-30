# The local server

`mcb serve <project>` starts a server for one project and prints its address. It is what the
web app talks to. It gives the same results as `mcb run` and `mcb options` for the same settings.

| Option | Meaning |
| --- | --- |
| `--port N` | Default 8420. With 0, any free port. A port in use is an error |
| `--threads N` | Threads for each job. Default: one for each processor |

The project does not have to be valid when the server starts: the app shows its errors until you fix
them. The server reads the files again for every request that needs them, so you do not have to
restart it after an edit.

## Access

The server listens on 127.0.0.1 only, and it has no password. So that a web page you visit
cannot use it:

- `Host` must be `127.0.0.1` or `localhost`, with the server's port.
- `Origin`, if sent, must be `http://` followed by that `Host`.
- A request with a body must have the type `application/json`.

The server refuses anything else, with status 403 for the first two and 415 for the last.

## The web app

`GET /` returns the app if its build came before the build of the program. Otherwise it returns a
note that says how to build the app. Its files are part of the program, so the server reads nothing
from disk.

```sh
cd web && npm ci && npm run build   # writes web/dist
cargo build --release               # puts web/dist into the program
```

The app may load only its own files, and no page may show it in a frame.

To work on the app itself, run `mcb serve` on the default port and `npm run dev` in `web`. The
development server passes `/api` on. It presents its own page's requests as the server's own,
and leaves a foreign `Origin` as it is, so that it is still refused.

The TypeScript types of everything below are in `web/src/api/types.ts`. They come from the Rust
types. A test fails when they are out of date, and says how to update them.

## Requests

Everything under `/api` is JSON, and never cached. An error has a `message` and, if the project has
mistakes, `errors`: a list of `{ file, path, line, message }`, where `line` can be `null`. A request
that the server cannot read has status 422. An unknown address has status 404, and one that does not
allow the method has 405.

### `GET /api/project`

The status is 200 even if the project has mistakes, so that the app can show them.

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

Starts a job and returns it, with status 201. You must give only `kind`:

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

Combos and trees have no campaigns, so their `campaign` can only be 1. `unfold` with another kind,
or with a graph that the project does not have, has status 422. The defaults and the rounding of
`runs` are those of the command that `kind` names. Status 422 means that the request or the project
has a mistake. Status 409 means that there is another job: each job uses every core, so there is
only one at a time.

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

The `request` of a tree has `unfold` as well. Its report is `{ info, root }`. `info` says what the
tree shows, as in `mcb tree --json`. `root` is the open start node, in the form that [a request to
open a node](#post-apijobsidopen) gives. Unlike the command, it has no nodes below the start.

A result is out of date if its `fingerprint` is not that of the project.

### `GET /api/jobs`

A list of all jobs, newest first, without `report`. The server keeps the last 20 in memory, and
forgets everything when it stops.

### `DELETE /api/jobs/<id>`

Cancels an active job, and returns it. The answer comes after the job stops, which is after its
current runs, so you can start another one at once. The job loses its results. A job that has ended
comes back unchanged.

### `POST /api/jobs/<id>/open`

Opens a node of the tree of a job:

```yaml
path:                                      # from the start; empty for the start itself
  - { node: climb.fight, way: cleared }
  - { node: climb.at_top, way: between }
  - { node: climb.between, way: train, forced: true }
```

The path is that of `mcb tree --open`, with the steps that every run begins with. A step with
`forced: true` forces its way on the runs, as `force` does in [`mcb tree`](RESULTS.md#what-if).
The server refuses unknown fields. A path that no run takes can be opened if the [exact
chances](RESULTS.md#exact-chances) reach it. Its node then has no runs, and only exact numbers. The
server has no setting for the limit of states, and uses the default.

The answer, with status 200, is the node: `path`, `chain` (at the start only), `policies`,
`children`, `others`, `gaps` and `untaken`, as in [`mcb tree`](RESULTS.md#the-tree). At a forced
node, each policy with runs also has `what_if`. A step of a folded call
also has `graph`, the one that `unfold` would show.

| Status | When |
| --- | --- |
| 404 | There is no such job |
| 422 | The server cannot read the request, or the job is not a tree. Or a path names an unknown node. Or it forces a step at a node that is not a choice. Or it forces a way that the node does not have. Or no run takes it and no spread reaches it. Then `taken` lists the longest start of it that is reached |
| 409 | The job has not ended |
| 410 | The job did not finish, or its tree is no longer kept |
| 500 | A run failed, or a module panicked, with its message |

The server keeps only the tree of the newest finished tree job, so that there is at most one in
memory. After another tree job finishes, a request to open a node of an earlier one has status 410.
Jobs of other kinds, and tree jobs that fail or that you cancel, do not replace the tree. The whole
server opens one node at a time, and a request waits its turn.

### `POST /api/jobs/<id>/search`

[Searches](RESULTS.md#search-the-tree) the runs of the tree of a job:

```yaml
name: lucky_coin            # a node, outcome, option or item
# or
formula: "gold >= 20"       # true or false, with no item
```

The request has exactly one of `name` and `formula`, and the server refuses unknown fields. The
answer, with status 200, is what was found, as `found` in `mcb tree --search` with `--json`.

For an item, `held` in the answer has one entry for each collection that held it. The request cannot
ask for one collection.

The statuses are those of a request to open a node. Status 422 also covers a name that nothing has,
and a formula that does not compile. A search waits its turn with the
requests to open a node.
