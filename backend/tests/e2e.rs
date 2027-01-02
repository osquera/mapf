//! Runs the real server and workers against a real database. Start these with
//! `task test:backend:e2e`, or set `E2E_DATABASE_URL` to a Postgres server where they
//! may create databases, and run
//! `cargo test --release -p mapf-server --features e2e --test e2e`.

use std::{
    collections::HashSet,
    process::{Child, Command},
    time::{Duration, Instant},
};

use reqwest::{multipart, Client, Method, Response, StatusCode};
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

const SERVER: &str = env!("CARGO_BIN_EXE_mapf-server");
const MAPS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../maps/mapf-map");
const PATIENCE: Duration = Duration::from_secs(120);

/// `tests/solver`, set to one of its modes.
fn solver(mode: &str) -> Vec<u8> {
    let mut wasm = include_bytes!("solver.wasm").to_vec();
    let marker = b"MODE=plan       ";
    let at = wasm.windows(marker.len()).position(|w| w == marker);
    let at = at.expect("solver.wasm has no mode") + 5;
    wasm[at..at + 11].copy_from_slice(format!("{mode:<11}").as_bytes());
    wasm
}

/// A server with a database of its own. Stops when dropped.
struct Arena {
    client: Client,
    url: String,
    admin: PgPool,
    db: PgPool,
    db_name: String,
    settings: Vec<(&'static str, String)>,
    // Outside the repository, so that no `.env` file is used
    dir: tempfile::TempDir,
    server: Option<Child>,
    workers: Vec<Child>,
}

impl Drop for Arena {
    fn drop(&mut self) {
        self.stop_workers();
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

impl Arena {
    async fn start(workers: usize, extra: &[(&'static str, &str)]) -> Self {
        let admin_url = std::env::var("E2E_DATABASE_URL").expect("E2E_DATABASE_URL is not set");
        let admin = eventually("the database", || async {
            PgPool::connect(&admin_url).await.ok()
        })
        .await;
        let db_name = format!("e2e_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE DATABASE {db_name}"))
            .execute(&admin)
            .await
            .unwrap();
        let (server_url, _) = admin_url.rsplit_once('/').expect("URL without a database");
        let db_url = format!("{server_url}/{db_name}");

        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);

        let mut settings = vec![
            ("DATABASE_URL", db_url.clone()),
            ("SERVER_PORT", port.to_string()),
            ("MAPS_DIR", MAPS.to_string()),
            ("RUST_LOG", "off".to_string()),
        ];
        settings.extend(extra.iter().map(|&(key, value)| (key, value.to_string())));
        let mut arena = Self {
            // The server closes connections when it rejects an upload
            client: Client::builder().pool_max_idle_per_host(0).build().unwrap(),
            url: format!("http://127.0.0.1:{port}"),
            admin,
            db: PgPool::connect(&db_url).await.unwrap(),
            db_name,
            settings,
            dir: tempfile::tempdir().unwrap(),
            server: None,
            workers: Vec::new(),
        };
        arena.server = Some(arena.command("serve").spawn().unwrap());
        eventually("the server", || async {
            arena
                .client
                .get(format!("{}/health", arena.url))
                .send()
                .await
                .ok()
        })
        .await;
        arena.start_workers(workers);
        arena
    }

    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(SERVER);
        command
            .arg(name)
            .current_dir(self.dir.path())
            .envs(self.settings.iter().map(|(key, value)| (key, value)));
        command
    }

    fn start_workers(&mut self, count: usize) {
        for _ in 0..count {
            self.workers.push(self.command("worker").spawn().unwrap());
        }
    }

    /// Kill them without warning, like a crash would.
    fn stop_workers(&mut self) {
        for mut worker in self.workers.drain(..) {
            let _ = worker.kill();
            let _ = worker.wait();
        }
    }

    /// Only after a successful test, to be able to look at the data otherwise.
    async fn delete(self) {
        let (admin, name) = (self.admin.clone(), self.db_name.clone());
        self.db.close().await;
        drop(self);
        sqlx::query(&format!("DROP DATABASE {name} WITH (FORCE)"))
            .execute(&admin)
            .await
            .unwrap();
    }

    async fn get(&self, path: &str) -> Value {
        let response = self
            .client
            .get(format!("{}{path}", self.url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        response.json().await.unwrap()
    }

    async fn post(&self, path: &str, request: &Value) -> Response {
        let url = format!("{}{path}", self.url);
        self.client.post(url).json(request).send().await.unwrap()
    }

    /// Something that only signed-in users can do, or try to.
    async fn signed_in(&self, method: Method, path: &str, session: &str, body: Value) -> Response {
        self.client
            .request(method, format!("{}{path}", self.url))
            .header("cookie", format!("session={session}"))
            .json(&body)
            .send()
            .await
            .unwrap()
    }

    async fn account(&self, session: &str) -> Value {
        let response = self.signed_in(Method::GET, "/api/account", session, json!({}));
        response.await.json().await.unwrap()
    }

    async fn link(&self, session: &str, request: &Value) -> Response {
        self.signed_in(Method::POST, "/api/account/links", session, request.clone())
            .await
    }

    async fn create_key(&self, session: &str) -> String {
        let response = self.signed_in(Method::POST, "/api/account/key", session, json!({}));
        let body: Value = response.await.json().await.unwrap();
        body["api_key"].as_str().unwrap().to_string()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.db).await.unwrap()
    }

    async fn upload(&self, path: &str, key: &str, wasm: Vec<u8>, request: Value) -> Response {
        let form = multipart::Form::new()
            .part("wasm", multipart::Part::bytes(wasm))
            .text("request", request.to_string());
        let request = self
            .client
            .post(format!("{}{path}", self.url))
            .multipart(form);
        request.bearer_auth(key).send().await.unwrap()
    }

    /// Create a user, as if they had opened a link from an email. Returns their session.
    async fn sign_up(&self, username: &str) -> String {
        sqlx::query(
            "INSERT INTO sign_ins (token_hash, email)
             VALUES (encode(sha256(convert_to($1, 'UTF8')), 'hex'), $1 || '@example.com')",
        )
        .bind(username)
        .execute(&self.db)
        .await
        .unwrap();
        let request = json!({ "token": username, "username": username });
        session(&self.post("/api/auth/finish", &request).await).expect("not signed in")
    }

    /// Create a user and return their API key.
    async fn register(&self, username: &str) -> String {
        self.create_key(&self.sign_up(username).await).await
    }

    async fn submit(&self, key: &str, mode: &str, suite: &str) -> Uuid {
        let request = json!({ "solver_name": mode, "suite": suite, "method": "cbs" });
        let response = self.upload("/api/submit", key, solver(mode), request).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let body: Value = response.json().await.unwrap();
        body["submission_id"].as_str().unwrap().parse().unwrap()
    }

    async fn finished(&self, submission: Uuid) -> Value {
        eventually("a submission", || async {
            let status = self.get(&format!("/api/submissions/{submission}")).await;
            (status["completed"] == true).then_some(status)
        })
        .await
    }

    async fn all_finished(&self) {
        eventually("all submissions", || async {
            let sql = "SELECT COUNT(*) FROM solver_submissions WHERE completed_at IS NULL";
            (self.count(sql).await == 0).then_some(())
        })
        .await
    }

    /// Queue a run on two agents that have to pass each other.
    async fn verify(&self, wasm: Vec<u8>) -> String {
        let request = json!({
            "map": { "width": 4, "height": 2, "tiles": [1, 1, 1, 1, 1, 1, 1, 1] },
            "starts": [{ "x": 0, "y": 0 }, { "x": 3, "y": 0 }],
            "goals": [{ "x": 3, "y": 0 }, { "x": 0, "y": 0 }],
        });
        let response = self.upload("/api/verify", "", wasm, request).await;
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let body: Value = response.json().await.unwrap();
        body["job_id"].as_str().unwrap().to_string()
    }

    async fn verified(&self, job: &str) -> Value {
        eventually("a verify job", || async {
            let status = self.get(&format!("/api/jobs/{job}")).await;
            (status["status"] == "done").then(|| status["result"].clone())
        })
        .await
    }

    /// Wait until a job is running for the nth time, then crash its worker and
    /// pretend that this was a while ago.
    async fn crash_worker(&mut self, attempt: i32) {
        let sql =
            format!("SELECT COUNT(*) FROM jobs WHERE status = 'running' AND attempts = {attempt}");
        eventually("a running job", || async {
            (self.count(&sql).await > 0).then_some(())
        })
        .await;
        self.stop_workers();
        sqlx::query(
            "UPDATE jobs SET heartbeat_at = NOW() - INTERVAL '1 hour' WHERE status = 'running'",
        )
        .execute(&self.db)
        .await
        .unwrap();
    }

    /// Submissions whose solver is stored.
    async fn stored(&self) -> HashSet<Uuid> {
        let sql = "SELECT id FROM solver_submissions WHERE wasm IS NOT NULL";
        let ids: Vec<Uuid> = sqlx::query_scalar(sql).fetch_all(&self.db).await.unwrap();
        ids.into_iter().collect()
    }
}

/// Retry until there is a result.
async fn eventually<T, F: std::future::Future<Output = Option<T>>>(
    what: &str,
    mut attempt: impl FnMut() -> F,
) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = attempt().await {
            return result;
        }
        assert!(start.elapsed() < PATIENCE, "Gave up waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

fn users(leaderboard: &Value) -> Vec<&str> {
    let entries = leaderboard["entries"].as_array().unwrap();
    entries
        .iter()
        .map(|e| e["username"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn ranks_submitted_solvers() {
    let mut arena = Arena::start(0, &[]).await;
    let request = json!({ "solver_name": "x", "suite": "empty" });
    // Small, because the server answers without reading the file
    let response = arena
        .upload("/api/submit", "wrong", b"x".to_vec(), request)
        .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (ann, bob, eve) = (
        arena.register("ann").await,
        arena.register("bob").await,
        arena.register("eve").await,
    );
    let request = json!({ "solver_name": "x", "suite": "nope" });
    let response = arena
        .upload("/api/submit", &ann, solver("plan"), request)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let request = json!({ "solver_name": "x", "suite": "empty", "method": "nope" });
    let response = arena
        .upload("/api/submit", &ann, solver("plan"), request)
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let useless = arena.submit(&eve, "wait", "empty").await;
    let naive = arena.submit(&bob, "naive", "empty").await;
    let good = arena.submit(&ann, "plan", "empty").await;

    // Nobody can fill the queue
    arena.submit(&ann, "naive", "empty").await;
    arena.submit(&ann, "wait", "empty").await;
    let request = json!({ "solver_name": "x", "suite": "empty" });
    let response = arena
        .upload("/api/submit", &ann, solver("plan"), request)
        .await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        users(&arena.get("/api/leaderboard?suite=empty").await).is_empty(),
        "not run yet"
    );

    arena.start_workers(2);
    arena.all_finished().await;
    let board = arena.get("/api/leaderboard?suite=empty").await;
    assert_eq!(board["entries"][0]["submission_id"], json!(good));
    assert_eq!(board["entries"][0]["method"], "cbs");
    let (good, naive, useless) = (
        arena.finished(good).await,
        arena.finished(naive).await,
        arena.finished(useless).await,
    );
    assert!(good["levels_solved"].as_u64() > naive["levels_solved"].as_u64());
    assert!(naive["levels_solved"].as_u64() > Some(0));
    assert_eq!(useless["levels_solved"], 0);

    // The ranked score is the average over all levels
    let results = good["results"].as_array().unwrap();
    assert_eq!(results.len(), 28);
    let average = results
        .iter()
        .map(|r| r["score"].as_f64().unwrap())
        .sum::<f64>()
        / 28.0;
    assert!((board["entries"][0]["score"].as_f64().unwrap() - average).abs() < 1e-4);
    let level = "scenario_id=scen-even/empty-8-8-even-1.scen&num_agents=10";
    let path = format!("/api/leaderboard/level?map_name=empty-8-8.map&{level}");
    let board = arena.get(&path).await;
    let entries = board["entries"].as_array().unwrap();
    assert_eq!(entries[0]["has_solution"], true);
    let id = entries[0]["submission_id"].as_str().unwrap();
    let solution = arena
        .get(&format!("/api/submissions/{id}/solution?{level}"))
        .await;
    assert_eq!(solution["cost"], entries[0]["cost"]);
    let moves = solution["moves"].as_array().unwrap();
    assert_eq!(moves.len(), 10);
    let cost: usize = moves.iter().map(|m| m.as_str().unwrap().len()).sum();
    assert_eq!(solution["cost"], cost);

    // Not only the best solver of a level can be replayed
    let mut naive_results = naive["results"].as_array().unwrap().iter();
    let easy = naive_results.find(|r| r["valid"] == true).unwrap();
    let board = arena
        .get(&format!(
            "/api/leaderboard/level?map_name={}&scenario_id={}&num_agents={}",
            easy["map_name"].as_str().unwrap(),
            easy["scenario_id"].as_str().unwrap(),
            easy["num_agents"],
        ))
        .await;
    let entries = board["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3, "two naive ones and a good one");
    assert!(entries.iter().all(|e| e["has_solution"] == true));
    let stored = "SELECT COUNT(*) FROM level_solutions";
    let levels_solved = "SELECT COUNT(DISTINCT (user_id, solver_name, scenario_id, num_agents))
        FROM verification_results JOIN solver_submissions s ON s.id = submission_id
        WHERE valid";
    assert_eq!(arena.count(stored).await, arena.count(levels_solved).await);

    // Not while it is under review
    sqlx::query("UPDATE solver_submissions SET review = 'flagged'")
        .execute(&arena.db)
        .await
        .unwrap();
    let url = format!("{}/api/submissions/{id}/solution?{level}", arena.url);
    let response = arena.client.get(url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    sqlx::query("UPDATE solver_submissions SET review = NULL")
        .execute(&arena.db)
        .await
        .unwrap();

    // Submitting a solver again brings back missing solutions, but adds no others
    sqlx::query("DELETE FROM level_solutions WHERE num_agents = 10")
        .execute(&arena.db)
        .await
        .unwrap();
    let again = arena.submit(&ann, "plan", "empty").await;
    arena.finished(again).await;
    let board = arena.get(&path).await;
    let entries = board["entries"].as_array().unwrap();
    let replayed = entries.iter().filter(|e| e["has_solution"] == true);
    let replayed: Vec<_> = replayed.map(|e| &e["submission_id"]).collect();
    assert_eq!(replayed, [&json!(again)]);
    let solved = format!("{levels_solved} AND (num_agents <> 10 OR solver_name = 'plan')");
    assert_eq!(arena.count(stored).await, arena.count(&solved).await);

    // A test run on the same level gets the same score
    let request = json!({
        "scenario_id": "scen-even/empty-8-8-even-1.scen", "num_agents": 10,
    });
    let response = arena
        .upload("/api/verify", "", solver("plan"), request)
        .await;
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let body: Value = response.json().await.unwrap();
    let result = arena.verified(body["job_id"].as_str().unwrap()).await;
    let ranked = results
        .iter()
        .find(|r| r["scenario_id"] == "scen-even/empty-8-8-even-1.scen" && r["num_agents"] == 10);
    assert_eq!(result["score"]["score"], ranked.unwrap()["score"]);
    let request = json!({ "scenario_id": "scen-even/empty-8-8-even-1.scen", "num_agents": 11 });
    let response = arena
        .upload("/api/verify", "", solver("plan"), request)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Being in one group's ranking doesn't put a solver in the overall one
    assert!(users(&arena.get("/api/leaderboard").await).is_empty());
    arena.delete().await;
}

/// Stands in for doi.org, where one paper exists. Returns its address.
async fn fake_doi_site() -> String {
    use axum::{http::HeaderMap, routing::get, Json};

    async fn paper(headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        if headers["accept"] != "application/vnd.citationstyles.csl+json" {
            return Err(StatusCode::NOT_ACCEPTABLE);
        }
        Ok(Json(json!({
            "title": "A New Solver",
            "author": [{ "given": "Ann", "family": "Li" }],
            "issued": { "date-parts": [[2026, 5]] },
        })))
    }
    let app = axum::Router::new().route("/10.48550/arXiv.2601.00001", get(paper));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn links_papers() {
    let arena = Arena::start(1, &[("DOI_URL", &fake_doi_site().await)]).await;
    let ann = arena.register("ann").await;
    let link = "https://arxiv.org/abs/2601.00001v2";
    let submit = |request: Value| arena.upload("/api/submit", &ann, solver("plan"), request);

    for (paper, method) in [
        ("https://example.com", None),
        ("10.9999/missing", None),
        (link, Some("cbs")),
    ] {
        let request =
            json!({ "solver_name": "x", "suite": "empty", "paper": paper, "method": method });
        assert_eq!(submit(request).await.status(), StatusCode::BAD_REQUEST);
    }
    let request = json!({ "solver_name": "x", "suite": "empty", "paper": link });
    assert_eq!(submit(request).await.status(), StatusCode::ACCEPTED);
    arena.all_finished().await;

    let paper = json!({
        "title": "A New Solver", "authors": "Li", "year": 2026,
        "url": "https://doi.org/10.48550/arXiv.2601.00001",
    });
    let level = "/api/leaderboard/level?map_name=empty-8-8.map&num_agents=10\
                 &scenario_id=scen-even/empty-8-8-even-1.scen";
    for path in ["/api/leaderboard?suite=empty", level] {
        let entry = &arena.get(path).await["entries"][0];
        assert_eq!((&entry["paper"], &entry["method"]), (&paper, &Value::Null));
    }

    // Only for people who submit
    let url = format!("{}/api/papers?reference={link}", arena.url);
    let response = arena.client.get(&url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = arena
        .client
        .get(&url)
        .bearer_auth(&ann)
        .send()
        .await
        .unwrap();
    assert_eq!(response.json::<Value>().await.unwrap(), paper);
    arena.delete().await;
}

#[tokio::test]
async fn limits_submissions() {
    let settings = [
        ("SUBMISSIONS_PER_DAY", "2"),
        ("UNLIMITED_USERS", "eve, cat"),
    ];
    let arena = Arena::start(0, &settings).await;
    let (ann, bob) = (arena.register("ann").await, arena.register("bob").await);
    let submit = |key: &str| {
        let (arena, key) = (&arena, key.to_string());
        async move {
            let request = json!({ "solver_name": "x", "suite": "empty" });
            let response = arena.upload("/api/submit", &key, solver("plan"), request);
            let response = response.await;
            (response.status(), response.text().await.unwrap())
        }
    };

    // Also if they arrive at the same time
    let (a, b, c, d) = tokio::join!(submit(&ann), submit(&ann), submit(&ann), submit(&ann));
    let (accepted, rejected): (Vec<_>, Vec<_>) = [a, b, c, d]
        .into_iter()
        .partition(|(status, _)| *status == StatusCode::ACCEPTED);
    assert_eq!(accepted.len(), 2);
    for (status, error) in rejected {
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(error.contains("possible in 24 h 0 min"), "{error}");
    }
    assert_eq!(submit(&bob).await.0, StatusCode::ACCEPTED);

    // The first one is now more than a day old
    sqlx::query(
        "UPDATE solver_submissions SET submitted_at = submitted_at - INTERVAL '25 hours'
         WHERE id = (SELECT s.id FROM solver_submissions s JOIN users u ON u.id = s.user_id
                     WHERE u.username = 'ann' ORDER BY s.submitted_at LIMIT 1)",
    )
    .execute(&arena.db)
    .await
    .unwrap();
    assert_eq!(submit(&ann).await.0, StatusCode::ACCEPTED);
    assert_eq!(submit(&ann).await.0, StatusCode::TOO_MANY_REQUESTS);

    // Some have no daily limit, but can't fill up the queue either
    let cat = arena.register("cat").await;
    for _ in 0..3 {
        assert_eq!(submit(&cat).await.0, StatusCode::ACCEPTED);
    }
    let (status, error) = submit(&cat).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(error.contains("3 submissions waiting"), "{error}");
    arena.delete().await;
}

#[tokio::test]
async fn survives_bad_solvers() {
    // Low enough to be reached before the time limit, even on a busy computer
    let limit = ("SOLVER_INSTRUCTION_LIMIT", "1000000000");
    let arena = Arena::start(2, &[limit]).await;
    for (wasm, expected) in [
        (solver("spin"), "instruction limit"),
        (solver("hog"), "ran out of memory (limit: 512 MB)"),
        (solver("panic"), "wasm trap"),
        (b"not a solver".to_vec(), "Failed to load WASM component"),
    ] {
        let result = arena.verified(&arena.verify(wasm).await).await;
        assert_eq!(result["valid"], false);
        let error = result["error"].as_str().unwrap();
        assert!(error.contains(expected), "expected {expected}, got {error}");
    }
    for (mode, expected) in [("wait", "invalid_goal"), ("naive", "edge_collision")] {
        let result = arena.verified(&arena.verify(solver(mode)).await).await;
        assert_eq!(result["valid"], false);
        assert_eq!(result["validation_errors"][0]["type"], expected);
    }

    // Everything still works, and test runs are not ranked
    let result = arena.verified(&arena.verify(solver("plan")).await).await;
    assert_eq!(result["valid"], true, "{result}");
    assert_eq!(result["stats"]["cost"], 8);
    // Without the other agent it would be 6
    assert_eq!(result["score"]["cost_score"], 75.0);
    assert_eq!(
        arena.count("SELECT COUNT(*) FROM solver_submissions").await,
        0
    );
    arena.delete().await;
}

#[tokio::test]
async fn recovers_from_crashed_workers() {
    // Long enough to be interrupted
    let limits = [
        ("SOLVER_INSTRUCTION_LIMIT", "10000000000000"),
        ("SOLVER_TIMEOUT_SECS", "20"),
    ];
    let mut arena = Arena::start(1, &limits).await;

    // Retried once, then the solver gets the blame
    let job = arena.verify(solver("spin")).await;
    for attempt in [1, 2] {
        arena.crash_worker(attempt).await;
        arena.start_workers(1);
    }
    let result = arena.verified(&job).await;
    assert_eq!(result["error"], "Solver crashed the worker");

    // A single crash doesn't affect a submission
    let key = arena.register("ann").await;
    let submission = arena.submit(&key, "naive", "empty").await;
    arena.crash_worker(1).await;
    arena.start_workers(1);
    let status = arena.finished(submission).await;
    assert_eq!(status["results"].as_array().unwrap().len(), 28);
    assert!(status["levels_solved"].as_u64() > Some(0));
    arena.delete().await;
}

/// The `e2e` feature adds a second version and stores 3 solvers per suite.
#[tokio::test]
async fn releases_new_levels() {
    let mut arena = Arena::start(3, &[]).await;
    let mut tied = Vec::new();
    for user in ["u1", "u2", "u3", "u4", "u5"] {
        let key = arena.register(user).await;
        tied.push(arena.submit(&key, "naive", "empty").await);
    }
    arena.all_finished().await;
    let first_three = HashSet::from([tied[0], tied[1], tied[2]]);
    assert_eq!(arena.stored().await, first_three, "ties go to the earliest");

    // Better solvers and specialists are stored, useless ones aren't
    let (ann, eve) = (arena.register("ann").await, arena.register("eve").await);
    let best = arena.submit(&ann, "plan", "empty").await;
    let specialist = arena.submit(&ann, "naive", "room").await;
    arena.submit(&eve, "wait", "maze").await;
    arena.all_finished().await;
    let stored = HashSet::from([best, specialist, tied[0], tied[1]]);
    assert_eq!(arena.stored().await, stored);

    let old_board = arena.get("/api/leaderboard?suite=empty").await;
    assert_eq!(
        arena.get("/api/versions").await,
        json!({ "versions": [1], "ranked": 1, "open": 1 })
    );

    // New submissions use the new levels, but the old ones stay ranked for now
    arena.stop_workers();
    assert!(arena.command("release-levels").status().unwrap().success());
    let during = json!({ "versions": [1, 2], "ranked": 1, "open": 2 });
    assert_eq!(arena.get("/api/versions").await, during);
    let new = arena.submit(&eve, "plan", "empty").await;
    assert_eq!(arena.get("/api/leaderboard?suite=empty").await, old_board);

    // They run before the stored solvers
    arena.start_workers(1);
    assert_eq!(arena.finished(new).await["version"], 2);
    let reruns = "SELECT COUNT(*) FROM solver_submissions
                  WHERE rerun_of IS NOT NULL AND completed_at IS NULL";
    assert!(arena.count(reruns).await > 0);
    arena.start_workers(2);
    arena.all_finished().await;

    let after = json!({ "versions": [1, 2], "ranked": 2, "open": 2 });
    assert_eq!(arena.get("/api/versions").await, after);
    let new_board = arena.get("/api/leaderboard?suite=empty").await;
    assert_eq!(new_board["version"], 2);
    assert_eq!(
        new_board["entries"][0]["method"], "cbs",
        "kept when run again"
    );
    assert_eq!(users(&new_board), ["ann", "eve", "u1", "u2"]);
    // The others are listed with their last rank
    let earlier: Vec<_> = new_board["earlier"].as_array().unwrap().iter().collect();
    let summary = |e: &&Value| json!([e["username"], e["version"], e["rank"], e["levels"]]);
    assert_eq!(
        earlier.iter().map(summary).collect::<Vec<_>>(),
        [
            json!(["u3", 1, 4, 28]),
            json!(["u4", 1, 5, 28]),
            json!(["u5", 1, 6, 28])
        ]
    );
    assert_eq!(
        arena.get("/api/leaderboard?suite=empty&version=1").await,
        old_board
    );
    let old_files =
        "SELECT COUNT(*) FROM solver_submissions WHERE version = 1 AND wasm IS NOT NULL";
    assert_eq!(arena.count(old_files).await, 0);

    // Doing it again changes nothing
    assert!(arena.command("release-levels").status().unwrap().success());
    assert_eq!(arena.get("/api/versions").await, after);
    arena.delete().await;
}

#[tokio::test]
async fn holds_suspicious_solvers_for_review() {
    let mut arena = Arena::start(0, &[]).await;
    let dir = arena.dir.path().join("secret");
    let status = arena
        .command("generate-secret-maps")
        .arg(&dir)
        .status()
        .unwrap();
    assert!(status.success());
    arena
        .settings
        .push(("SECRET_MAPS_DIR", dir.to_str().unwrap().to_string()));

    // An honest solver passes
    let (ann, bob) = (arena.register("ann").await, arena.register("bob").await);
    arena.start_workers(2);
    let honest = arena.submit(&ann, "plan", "empty").await;
    assert_eq!(arena.finished(honest).await["under_review"], false);
    assert!(arena.count("SELECT COUNT(*) FROM secret_results").await > 0);

    // With these limits, nobody does
    arena.stop_workers();
    let path = dir.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["limits"]["max_quality_gap"] = json!(-1.0);
    std::fs::write(&path, manifest.to_string()).unwrap();
    arena.start_workers(2);
    let held = arena.submit(&bob, "plan", "empty").await;
    let status = arena.finished(held).await;
    assert_eq!(status["under_review"], true);
    assert_eq!(status["results"].as_array().unwrap().len(), 28);
    assert!(
        !status.to_string().contains("secret"),
        "tells nothing about the secret maps"
    );

    let level = "/api/leaderboard/level?map_name=empty-8-8.map&num_agents=10\
                 &scenario_id=scen-even/empty-8-8-even-1.scen";
    let boards = ["/api/leaderboard?suite=empty", level];
    for path in boards {
        assert_eq!(users(&arena.get(path).await), ["ann"]);
    }

    // Until an admin approves it
    let review = String::from_utf8(arena.command("review").output().unwrap().stdout).unwrap();
    assert!(review.contains(&held.to_string()) && !review.contains(&honest.to_string()));
    let approve = |id: Uuid| {
        arena
            .command("approve")
            .arg(id.to_string())
            .status()
            .unwrap()
            .success()
    };
    assert!(approve(held));
    assert!(!approve(honest), "it wasn't held");
    for path in boards {
        assert_eq!(users(&arena.get(path).await), ["ann", "bob"]);
    }
    arena.delete().await;
}

/// The session that a response starts.
fn session(response: &Response) -> Option<String> {
    let cookie = response.headers().get("set-cookie")?.to_str().unwrap();
    assert!(cookie.contains("; HttpOnly; SameSite=Lax"));
    let (token, _) = cookie.strip_prefix("session=")?.split_once(';')?;
    Some(token.to_string())
}

/// Stands in for an email service. Returns its address, and the emails it receives.
async fn fake_mail_server() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("smtp://{}", listener.local_addr().unwrap());
    let (sender, emails) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (reader, mut writer) = stream.split();
            let mut lines = BufReader::new(reader).lines();
            writer.write_all(b"220 test\r\n").await.unwrap();
            let (mut email, mut in_data) = (String::new(), false);
            while let Ok(Some(line)) = lines.next_line().await {
                let answer = match line.as_str() {
                    "." if in_data => {
                        in_data = false;
                        sender.send(std::mem::take(&mut email)).unwrap();
                        "250 ok"
                    }
                    _ if in_data => {
                        email += &format!("{line}\n");
                        continue;
                    }
                    "DATA" => {
                        in_data = true;
                        "354 go on"
                    }
                    "QUIT" => "221 bye",
                    _ => "250 ok",
                };
                let answer = format!("{answer}\r\n");
                if writer.write_all(answer.as_bytes()).await.is_err() {
                    break;
                }
            }
        }
    });
    (url, emails)
}

/// Stands in for GitHub and ORCID. Each code belongs to one account.
async fn fake_provider() -> String {
    use axum::{
        extract::Form,
        http::HeaderMap,
        routing::{get, post},
        Json, Router,
    };
    use std::collections::HashMap;

    async fn token(Form(form): Form<HashMap<String, String>>) -> Result<Json<Value>, StatusCode> {
        assert_eq!(form["client_secret"], "secret");
        assert_eq!(form["redirect_uri"], "https://mapf.test/account");
        match form["code"].as_str() {
            "octocat" if form["code_verifier"] == "verifier" => {
                Ok(Json(json!({ "access_token": "token" })))
            }
            "researcher" => Ok(Json(
                json!({ "access_token": "x", "orcid": "0000-0001", "name": null }),
            )),
            // GitHub's errors
            "expired" => Ok(Json(json!({ "error": "bad_verification_code" }))),
            _ => Err(StatusCode::BAD_REQUEST),
        }
    }
    async fn user(headers: HeaderMap) -> Json<Value> {
        assert_eq!(headers["authorization"], "Bearer token");
        assert!(headers.contains_key("user-agent"));
        Json(json!({ "id": 7, "login": "octocat", "email": "not@stored" }))
    }
    let app = Router::new()
        .route("/login/oauth/access_token", post(token))
        .route("/oauth/token", post(token))
        .route("/user", get(user));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn links_accounts() {
    let fake = fake_provider().await;
    let settings = [
        ("SITE_URL", "https://mapf.test"),
        ("GITHUB_CLIENT_ID", "id"),
        ("GITHUB_CLIENT_SECRET", "secret"),
        ("GITHUB_URL", &fake),
        ("GITHUB_API_URL", &fake),
        ("ORCID_CLIENT_ID", "id"),
        ("ORCID_CLIENT_SECRET", "secret"),
        ("ORCID_URL", &fake),
    ];
    let arena = Arena::start(1, &settings).await;
    let options = arena.get("/api/auth/providers").await;
    assert_eq!(options["providers"].as_array().unwrap().len(), 2);
    assert_eq!(options["email"], false, "not set up");
    assert!(!options.to_string().contains("secret"));

    let (ann, bob) = (arena.sign_up("ann").await, arena.sign_up("bob").await);
    let github = json!({ "provider": "github", "code": "octocat", "code_verifier": "verifier" });
    let orcid = json!({ "provider": "orcid", "code": "researcher" });

    // Only with a valid session and code
    let response = arena.link("wrong", &github).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    for code in ["expired", "wrong"] {
        let request = json!({ "provider": "github", "code": code, "code_verifier": "verifier" });
        let response = arena.link(&ann, &request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = arena.post("/api/auth/oauth", &request).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    let request = json!({ "provider": "nope", "code": "octocat" });
    let response = arena.link(&ann, &request).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(arena.account(&ann).await["linked"], json!([]));

    // Twice, because people may repeat it after changing their name
    for request in [&github, &orcid, &github] {
        assert_eq!(arena.link(&ann, request).await.status(), StatusCode::OK);
    }
    let github_link = json!({ "provider": "github", "handle": "octocat" });
    let orcid_link = json!({ "provider": "orcid", "handle": "0000-0001" });
    assert_eq!(
        arena.account(&ann).await,
        json!({
            "username": "ann",
            "email": "ann@example.com",
            "has_api_key": false,
            "linked": [github_link, orcid_link],
        })
    );

    // Everyone sees it
    let key = arena.create_key(&ann).await;
    arena.submit(&key, "plan", "empty").await;
    arena.all_finished().await;
    let level = "/api/leaderboard/level?map_name=empty-8-8.map&num_agents=10\
                 &scenario_id=scen-even/empty-8-8-even-1.scen";
    for path in ["/api/leaderboard?suite=empty", level] {
        let entry = &arena.get(path).await["entries"][0];
        assert_eq!(
            (&entry["github"], &entry["orcid"]),
            (&json!("octocat"), &json!("0000-0001"))
        );
    }

    // Nobody can take it from someone who may need it to sign in
    let response = arena.link(&bob, &github).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(arena.account(&bob).await["linked"], json!([]));

    // It opens the account it is linked to
    let response = arena.post("/api/auth/oauth", &orcid).await;
    let again = session(&response).unwrap();
    assert_eq!(arena.account(&again).await["username"], "ann");
    let unlink = |session: String, provider: &str| {
        let path = format!("/api/account/links/{provider}");
        let arena = &arena;
        async move {
            let response = arena.signed_in(Method::DELETE, &path, &session, json!({}));
            response.await.status()
        }
    };
    for provider in ["github", "orcid"] {
        let status = unlink(ann.clone(), provider).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    // Now it belongs to nobody, so it can be used for a new account
    let response = arena.post("/api/auth/oauth", &github).await;
    assert_eq!(session(&response), None);
    let result: Value = response.json().await.unwrap();
    assert_eq!(result["suggested_username"], "octocat");
    let request = json!({ "token": result["token"], "username": "octocat" });
    let octocat = session(&arena.post("/api/auth/finish", &request).await).unwrap();
    assert_eq!(
        arena.account(&octocat).await,
        json!({
            "username": "octocat", "email": null, "has_api_key": false, "linked": [github_link],
        })
    );
    // That is the only way to sign in, until there is another
    let status = unlink(octocat.clone(), "github").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(arena.link(&octocat, &orcid).await.status(), StatusCode::OK);
    assert_eq!(unlink(octocat, "github").await, StatusCode::NO_CONTENT);
    arena.delete().await;
}

#[tokio::test]
async fn signs_in_with_email() {
    let (mail_url, mut emails) = fake_mail_server().await;
    let settings = [
        ("SITE_URL", "https://mapf.test"),
        ("CORS_ALLOWED_ORIGINS", "https://mapf.test"),
        ("SMTP_URL", mail_url.as_str()),
        ("MAIL_FROM", "mapf.dev <hello@mapf.test>"),
    ];
    let arena = Arena::start(0, &settings).await;
    assert_eq!(arena.get("/api/auth/providers").await["email"], true);
    let mut ask = async |email: &str| {
        let response = arena
            .post("/api/auth/email", &json!({ "email": email }))
            .await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let email = emails.recv().await.unwrap();
        // As mail apps decode it
        let email = email.replace("=\n", "").replace("=3D", "=");
        let (_, rest) = email
            .split_once("https://mapf.test/account#token=")
            .unwrap();
        (rest[..32].to_string(), email)
    };
    let finish = async |token: &str, username: Option<&str>| {
        let request = json!({ "token": token, "username": username });
        let response = arena.post("/api/auth/finish", &request).await;
        let session = session(&response);
        (session, response.json::<Value>().await.unwrap())
    };

    // New users pick a name, and can try again if it isn't possible
    let (token, email) = ask("ann@example.com").await;
    assert!(email.contains("To: ann@example.com") && email.contains("hello@mapf.test"));
    let (session, result) = finish(&token, None).await;
    assert_eq!((session, &result["signed_in"]), (None, &json!(false)));
    assert_eq!(
        finish(&token, Some("ann b")).await.1["error"],
        "Usernames have up to 40 characters: a-z, 0-9, and - _ ."
    );
    let ann = finish(&token, Some("Ann")).await.0.unwrap();
    assert_eq!(arena.account(&ann).await["username"], "Ann");
    assert!(finish(&token, None).await.1["error"]
        .as_str()
        .unwrap()
        .contains("already used"));

    // Names are taken whatever their case, and nothing is left of failed attempts
    let (token, _) = ask("bob@example.com").await;
    let error = finish(&token, Some("ann")).await.1["error"].clone();
    assert_eq!(error, "This username is taken");
    assert_eq!(arena.count("SELECT COUNT(*) FROM users").await, 1);
    assert!(finish(&token, Some("bob")).await.0.is_some());

    // The same address is the same user
    let (token, _) = ask("ANN@example.com").await;
    let again = finish(&token, None).await.0.unwrap();
    assert_eq!(arena.account(&again).await["username"], "Ann");

    // Links don't work for long
    let (token, _) = ask("ann@example.com").await;
    sqlx::query("UPDATE sign_ins SET created_at = NOW() - INTERVAL '16 minutes'")
        .execute(&arena.db)
        .await
        .unwrap();
    assert!(finish(&token, None).await.0.is_none());

    // Nobody can flood an inbox
    for _ in 0..4 {
        ask("ann@example.com").await;
    }
    let request = json!({ "email": "Ann@example.com" });
    let response = arena.post("/api/auth/email", &request).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);

    // Keys can only submit solvers. A new one replaces the old one
    let old = arena.create_key(&ann).await;
    let key = arena.create_key(&ann).await;
    assert_eq!(arena.account(&ann).await["has_api_key"], true);
    let request = json!({ "solver_name": "x", "suite": "nope" });
    for (key, expected) in [
        (&old, StatusCode::UNAUTHORIZED),
        (&key, StatusCode::NOT_FOUND),
    ] {
        let response = arena.upload("/api/submit", key, solver("plan"), request.clone());
        assert_eq!(response.await.status(), expected);
    }
    for path in ["/api/account/key", "/api/account/links"] {
        let url = format!("{}{path}", arena.url);
        let request = arena.client.post(url).bearer_auth(&key).json(&json!({
            "provider": "github", "code": "octocat"
        }));
        let status = request.send().await.unwrap().status();
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Other websites can't use the session, and ours may
    for (origin, expected) in [
        ("https://evil.test", StatusCode::UNAUTHORIZED),
        ("https://mapf.test", StatusCode::OK),
    ] {
        let response = arena
            .client
            .post(format!("{}/api/account/key", arena.url))
            .header("cookie", format!("session={again}"))
            .header("origin", origin)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
        let allowed = response.headers().get("access-control-allow-origin");
        assert_eq!(allowed.is_some(), expected == StatusCode::OK);
    }

    // Signing out ends this session only
    arena
        .signed_in(Method::DELETE, "/api/auth/session", &again, json!({}))
        .await;
    assert_eq!(
        arena.account(&again).await["error"],
        "You are not signed in"
    );
    assert_eq!(arena.account(&ann).await["username"], "Ann");
    arena.delete().await;
}

#[tokio::test]
async fn limits_sign_ins() {
    let arena = Arena::start(0, &[]).await;
    let mut sent = 0;
    let last = loop {
        let request = json!({ "email": format!("u{sent}@example.com") });
        let status = arena.post("/api/auth/email", &request).await.status();
        if status != StatusCode::NO_CONTENT {
            break status;
        }
        sent += 1;
        assert!(sent < 200, "no limit");
    };
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    arena.delete().await;
}
