# MAPF Backend Server

Rust backend for mapf.dev with WASM solver verification using wasmtime.

## Features

- **WASM Component Model Execution**: Uses wasmtime with Component Model support
- **Instruction Counting**: Deterministic fuel-based instruction metering
- **Authentication**: Sign-in with GitHub, ORCID or email, and API keys for scripts
- **Database**: PostgreSQL for storing submissions and leaderboard
- **Validation**: Comprehensive MAPF solution validation (ported from TypeScript)

## Setup

1. Install PostgreSQL:
   ```bash
   # Ubuntu/Debian
   sudo apt install postgresql

   # macOS
   brew install postgresql
   ```

2. Create database:
   ```bash
   task db:create
   ```

3. Run migrations:
   ```bash
   task db:migrate
   ```

4. Configure environment:
   ```bash
   cp .env.example .env
   # Edit .env with your settings
   ```

5. Start server:
   ```bash
   task dev:backend
   ```

## API Endpoints

### Public Endpoints

- **POST /api/verify** - Verify a WASM solver without storing (testing)
  - Body: [solver upload](#solver-uploads) with `{ map: MapData, starts: Coordinate[], goals: Coordinate[] }`
  - Returns: 202 with `{ job_id }`

- **GET /api/jobs/:id** - Status of a verify job
  - Returns: `{ status: "queued" | "running" | "done", jobs_ahead, result }`, where `result` holds the validation result and stats once done. Kept for one hour

- **GET /api/versions** - Versions of the levels: `{ versions, ranked, open }`, see [Adding levels](#adding-levels)

- **GET /api/suites** - Suites a solver can be submitted to, with their levels
  - Query params: `version` (default: the one open for submissions)

- **GET /api/papers?reference=** - Title, authors and year of a paper, from its DOI or arXiv link (requires authentication)
- **GET /api/methods** - Kinds of solvers (`src/methods.rs`), with the papers that introduced them

- **GET /api/leaderboard** - Rank solvers over a whole suite. `earlier` lists solvers that were last ranked in an earlier version
  - Query params: `version` (default: the one currently ranked), `suite` (default: `all`), `sort` (`score`, `cost` or `speed`), `limit` (default: 100)

- **GET /api/leaderboard/level** - Rank solvers on a single level
  - Query params: `version`, `map_name`, `scenario_id`, `num_agents`, `sort`, `limit`

- **GET /api/auth/providers** - Ways to sign in: `{ email, providers }`, with the address to sign in at for each provider

- **GET /api/submissions/:id** - Progress and per-level results of a submission

### Authenticated Endpoints

Signing in on the website sets a session cookie, which all of these need. Scripts can use
an API key for `/api/submit` instead.

- **POST /api/auth/email** - Email a link to sign in with, to `{ email }`. Links work once, for 15 minutes

- **POST /api/auth/oauth** - Sign in with the GitHub or ORCID account the user has just signed in to (`src/oauth.rs`)
  - Body: `{ provider, code, code_verifier? }`
  - Returns: `{ signed_in, token, suggested_username }`. New users aren't signed in yet, and have to pick a username

- **POST /api/auth/finish** - Sign in with the token from an email, or sign up
  - Body: `{ token, username? }`
  - Returns: the same as `/api/auth/oauth`

- **DELETE /api/auth/session** - Sign out

- **GET /api/account** - The signed-in user: `{ username, email, has_api_key, linked: [{ provider, handle }] }`

- **POST /api/account/key** - Create an API key: `{ api_key }`. An earlier one stops working

- **POST /api/account/links** - Link another GitHub or ORCID account, which can then be used to sign in too
  - Body: `{ provider, code, code_verifier? }`

- **DELETE /api/account/links/:provider** - Remove a linked account, unless it is the only way to sign in

- **POST /api/submit** - Submit verified solver to leaderboard
  - Header: `Authorization: Bearer <api_key>`, or a session cookie
  - Body: [solver upload](#solver-uploads) with `{ solver_name: string, suite: string, method?: string, paper?: string }`, where `method` is an `id` from `/api/methods`, and `paper` the DOI or arXiv link of a paper to show instead
  - Runs the solver on every level of the suite. Single levels can't be submitted, only tested with `/api/verify`
  - Returns: 202 with `{ submission_id, levels }`

### Job queue

Requests are queued in the `jobs` table and handled by three programs, so that a
solver which breaks out of its sandbox finds nothing to steal or change:

| Command | Has access to | Runs solvers |
|---|---|---|
| `mapf-server serve` | Database, internet | No |
| `mapf-server worker` | Database, secret maps | No |
| `mapf-server runner` | One solver and one level at a time | Yes |

- The worker takes jobs, alternating between submissions and anonymous verify
  requests, and sends one level at a time to the runner over a Unix socket
  (`RUNNER_SOCKET`). It limits the size of the answer and checks every path itself.
- The runner starts a new process for each level. Before looking at the solver,
  that process permanently gives up opening files, using the network, starting
  programs and signalling other processes (`src/sandbox.rs`). The runner tests this
  when it starts, and refuses to run solvers if it doesn't work.
- With Docker Compose, the runner's container uses gVisor, which handles its system
  calls instead of the real Linux kernel. See [DEPLOYMENT.md](../DEPLOYMENT.md).
- Inside that process, Wasmtime limits memory, instructions and time.

A solver that breaks out could still send a wrong instruction count, so rerun top
entries before you rely on their speed score. Install Wasmtime's security updates
promptly (`cargo update -p wasmtime -p wasmtime-wasi`).

Plain `mapf-server` runs the web server and a worker in one process, for
development. Without `RUNNER_SOCKET` the worker starts the solver processes itself.
They are locked down in the same way on Linux, and **not at all on other systems**.

Run several workers for more throughput. If one dies, its job is retried once. At
most 20 verify requests, and 3 submissions per user, can wait at a time.

### Solver uploads

`/api/verify` and `/api/submit` take `multipart/form-data` with two parts:

- `wasm`: the solver component as a binary file, at most `MAX_WASM_SIZE_MB` (default 10)
- `request`: the remaining fields as JSON

```bash
curl http://localhost:3000/api/verify \
  -F wasm=@solver.wasm \
  -F 'request={"map":{"width":2,"height":1,"tiles":[1,1]},"starts":[{"x":0,"y":0}],"goals":[{"x":1,"y":0}]}'
```

If you raise `MAX_WASM_SIZE_MB`, also raise `MAX_WASM_BYTES` in
`frontend/src/lib/api/client.ts` and `client_max_body_size` in nginx.

### Adding levels

Levels come in versions, and scores from different versions are never compared. To
add levels:

1. Add a version to `VERSIONS` in `src/suites.rs`. Never change one that has been
   released. The files of new maps go in `maps/mapf-map`. If a map has no multi-agent
   scenarios, `solvers/mapf-core/examples/generate_scenarios.rs` makes them.
2. Find their lowest possible costs with `solvers/mapf-optimal`, see its `src/main.rs`.
3. Deploy. Nothing changes for users yet.
4. If maps or agent counts changed, generate new secret maps for the worker, see
   [Memorisation check](#memorisation-check).
5. Run `mapf-server release-levels` with the server's settings.

New submissions then use the new version, and the stored solvers are run on it with
lower priority. The leaderboard keeps showing the old version until they are done.
Afterwards the old one is still available with `?version=`.

A solver's file is only stored while it is among the 20 best of a suite, counting
only each person's best solver there. Other files are deleted after running, so their
authors have to submit them again to be ranked on new levels.

### Scoring

- `cost`: sum over agents of the timestep at which each reaches its goal for good. Waiting on the way counts, staying at the goal afterwards doesn't
- `makespan`: the latest of those timesteps

A suite (`src/suites.rs`) is `all` or one map group. Its levels are two scenarios
per map with 10, 30, 90, 300 and 1,000 agents, as far as they fit. After a failure, larger agent counts on the
same scenario are skipped and count as unsolved.

Each solved level gets up to 100 points (`src/scoring.rs`), an unsolved one 0, and a
suite's score is the average over all its levels:

| Part | Points | |
|---|---|---|
| Cost | 50 | lowest possible cost / achieved cost |
| Optimal | 20 | all or nothing |
| Speed | 30 | 28 at 1 million instructions, 22 at 10 million, 15 at 100 million, 7 at 1 billion, 0 from 10 billion on |

The lowest possible costs are in `src/bounds.tsv`, found by an exact solver
(`solvers/mapf-optimal`). It can't solve every level. For the others, the file has a
cost that no solution can be below. A solution that matches it is certainly optimal.
If one doesn't, we can't tell, so the optimal bonus is left out and the other parts
are scaled up to 100.

Scores don't depend on other solvers. Changing the rules only affects new
submissions, so start over with an empty leaderboard if you do. Solvers submitted to
`all` are also ranked in every group.

### Memorisation check

The ranked levels are public, so answers could be stored inside a solver. Every
submission is therefore also run on secret maps. Each is an altered twin of a
public map, so a real solver does about equally well on both. A submission is
flagged, and left off the leaderboard, if its solutions are much worse on the
secret maps or take many times the instructions. The more maps are compared, the
smaller the allowed difference. Which maps have a twin and the
exact limits are chosen at random with the maps, and stored next to them in
`manifest.json`, where you can adjust the limits.

```bash
# Once, on the worker's machine and outside the repository
mapf-server generate-secret-maps /opt/mapf/secret-maps
# Then set SECRET_MAPS_DIR=/opt/mapf/secret-maps for the worker

# Or with Docker Compose, in the folder with docker-compose.yml. Then restart the worker
mkdir -p secret-maps
docker run --rm -u "$(id -u)" -e DATABASE_URL=unused -v "$PWD/secret-maps:/out" \
  mapf-server:latest /app/mapf-server generate-secret-maps /out

mapf-server review         # list flagged submissions
mapf-server approve <id>   # rank one anyway
```

Without `SECRET_MAPS_DIR` nothing is checked. Never publish the secret maps or the
`secret_results` table, and keep a backup: with a new set, results are no longer
comparable with earlier ones.

## Docker Deployment

```bash
# Build and run with docker-compose
task docker:run

# Or build manually
task docker:build
docker run -p 3000:3000 -e DATABASE_URL=postgres://... mapf-server:latest
```

## Architecture

```
backend/
├── src/
│   ├── main.rs           # Server setup
│   ├── config.rs         # Configuration
│   ├── db.rs             # Database models & queries
│   ├── auth.rs           # Sessions and API keys
│   ├── mail.rs           # Emails with sign-in links
│   ├── benchmark.rs      # Loads ranked levels from the server's own maps
│   ├── validation.rs     # MAPF solution validation (ported from TS)
│   ├── executor.rs       # Wasmtime Component Model executor
│   ├── worker.rs         # Works through queued solver jobs
│   ├── runner.rs         # Runs each level in a process of its own
│   ├── sandbox.rs        # Locks those processes down
│   ├── suites.rs         # Map groups solvers are ranked on
│   ├── scoring.rs        # Points for a solved level
│   ├── secret.rs         # Detects memorised answers with secret maps
│   └── api/
│       ├── auth.rs       # Auth endpoints
│       ├── solver.rs     # Verification & submission
│       ├── jobs.rs       # Verify job status
│       ├── submissions.rs # Submission progress & results
│       └── leaderboard.rs # Leaderboard queries
├── migrations/           # SQL migrations
├── Cargo.toml
├── Dockerfile
└── docker-compose.yml
```

## Database Schema

- **users**: User accounts
- **api_keys**: API keys for submitting solvers from scripts
- **sign_ins**, **sessions**: Unfinished sign-ins, and users who are signed in
- **solver_submissions**: Submitted solvers with metadata
- **verification_results**: Verification results for leaderboard
- **secret_results**: Results on secret maps, never shown to anyone
- **jobs**: Queue of solver runs
- **linked_accounts**: GitHub and ORCID accounts of users
- **level_versions**: Released versions of the ranked levels

## Development

```bash
# Run the unit tests
cargo test

# Run the server and workers against a temporary database (needs Docker)
task test:backend:e2e

# Format and check all code
task format
task check

# Run with auto-reload (install cargo-watch)
cargo watch -x run
```
