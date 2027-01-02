use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use chrono::{Datelike, FixedOffset, NaiveDate, Utc};
use futures::future::join_all;
use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};

use crate::translations::{
    lol_team_color, translate_f1_driver, translate_f1_race, translate_f1_team, translate_lol_role,
    translate_nba_team, translate_ucl_club, translate_vct_team,
};

const REQUEST_TIMEOUT_SECS: u64 = 10;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
    AppleWebKit/537.36 (KHTML, like Gecko) \
    Chrome/124.0.0.0 Safari/537.36";
const LOL_API_KEY: &str = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z";

pub fn local_tz() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("valid UTC+8")
}

fn build_client(proxy_url: &str) -> Result<Client, String> {
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(6))
        .user_agent(USER_AGENT)
        .pool_max_idle_per_host(10);
    let p = proxy_url.trim();
    if !p.is_empty() {
        let proxy = reqwest::Proxy::all(p).map_err(|e| format!("代理格式错误: {e}"))?;
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|e| e.to_string())
}

async fn get_text(client: &Client, url: &str, api_key: Option<&str>) -> Result<String, String> {
    let mut req = client
        .get(url)
        .header("Accept", "application/json, text/html, application/xml, */*");
    if let Some(k) = api_key {
        req = req.header("x-api-key", k);
    }
    let resp = req.send().await.map_err(|e| e.to_string())?;
    resp.text().await.map_err(|e| e.to_string())
}

async fn get_json(client: &Client, url: &str, api_key: Option<&str>) -> Result<Value, String> {
    let text = get_text(client, url, api_key).await?;
    serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())
}

fn is_within_days(date_str: &str, days: i64, now_date: NaiveDate) -> bool {
    if date_str.len() < 10 {
        return false;
    }
    let Some(dt) = NaiveDate::parse_from_str(&date_str[..10], "%Y-%m-%d").ok() else {
        return false;
    };
    let diff = (now_date - dt).num_days();
    (-1..=days).contains(&diff)
}

fn val_i64(v: Option<&Value>) -> i64 {
    let Some(val) = v else { return 0 };
    val.as_i64()
        .or_else(|| val.as_f64().map(|f| f as i64))
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()).map(|f| f as i64))
        .unwrap_or(0)
}

fn val_f64(v: Option<&Value>) -> f64 {
    let Some(val) = v else { return 0.0 };
    val.as_f64()
        .or_else(|| val.as_i64().map(|i| i as f64))
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .unwrap_or(0.0)
}

fn val_str(v: Option<&Value>) -> &str {
    v.and_then(Value::as_str).unwrap_or("")
}

fn fmt_pts(pts: f64) -> String {
    if (pts - pts.round()).abs() < 1e-6 {
        format!("{}", pts.round() as i64)
    } else {
        format!("{pts}")
    }
}

// =============================================================================
// 1. F1
// =============================================================================
async fn fetch_f1(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());
    let now_year = now.year();
    let mut season_used = now_year.to_string();

    let res: Result<(Value, Value), String> = async {
        let mut drv_json = get_json(
            &client,
            &format!("https://api.jolpi.ca/ergast/f1/{now_year}/driverStandings.json"),
            None,
        )
        .await?;
        let mut drv_lists = drv_json
            .pointer("/MRData/StandingsTable/StandingsLists")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        if drv_lists.is_empty() {
            season_used = (now_year - 1).to_string();
            drv_json = get_json(
                &client,
                &format!("https://api.jolpi.ca/ergast/f1/{season_used}/driverStandings.json"),
                None,
            )
            .await?;
            drv_lists = drv_json
                .pointer("/MRData/StandingsTable/StandingsLists")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
        }

        let con_url = format!("https://api.jolpi.ca/ergast/f1/{season_used}/constructorStandings.json");
        let race_url = format!("https://api.jolpi.ca/ergast/f1/{season_used}/last/results.json");
        let (con_res, race_res) = tokio::join!(
            get_json(&client, &con_url, None),
            get_json(&client, &race_url, None),
        );
        let con_json = con_res?;
        let race_json = race_res?;

        let mut driver_standings = Vec::new();
        if let Some(first) = drv_lists.first() {
            for row in first
                .get("DriverStandings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let drv = row.get("Driver").unwrap_or(&Value::Null);
                let cons = row
                    .get("Constructors")
                    .and_then(Value::as_array)
                    .and_then(|a| a.first())
                    .unwrap_or(&Value::Null);
                let team_en = val_str(cons.get("name"));
                let (team_cn, team_color) = translate_f1_team(team_en);
                let given = val_str(drv.get("givenName"));
                let family = val_str(drv.get("familyName"));
                let code = {
                    let c = val_str(drv.get("code"));
                    if c.is_empty() {
                        family.chars().take(3).collect::<String>().to_uppercase()
                    } else {
                        c.to_string()
                    }
                };
                driver_standings.push(json!({
                    "position": val_i64(row.get("position")),
                    "code": code,
                    "number": val_str(drv.get("permanentNumber")),
                    "driver_cn": translate_f1_driver(given, family),
                    "driver_en": format!("{given} {family}").trim(),
                    "team_cn": team_cn,
                    "team_en": team_en,
                    "team_color": team_color,
                    "points": val_f64(row.get("points")),
                    "wins": val_i64(row.get("wins")),
                }));
            }
        }

        let mut constructor_standings = Vec::new();
        if let Some(first) = con_json
            .pointer("/MRData/StandingsTable/StandingsLists/0")
        {
            for row in first
                .get("ConstructorStandings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let cons = row.get("Constructor").unwrap_or(&Value::Null);
                let team_en = val_str(cons.get("name"));
                let (team_cn, team_color) = translate_f1_team(team_en);
                constructor_standings.push(json!({
                    "position": val_i64(row.get("position")),
                    "team_cn": team_cn,
                    "team_en": team_en,
                    "team_color": team_color,
                    "points": val_f64(row.get("points")),
                    "wins": val_i64(row.get("wins")),
                }));
            }
        }

        let mut race_round = String::new();
        let mut race_en = String::new();
        let mut race_cn = String::new();
        let mut circuit = String::new();
        let mut race_date = String::new();
        let mut race_results = Vec::new();

        if let Some(race) = race_json.pointer("/MRData/RaceTable/Races/0") {
            race_round = val_str(race.get("round")).to_string();
            race_en = val_str(race.get("raceName")).to_string();
            race_cn = translate_f1_race(&race_en);
            circuit = val_str(race.pointer("/Circuit/circuitName")).to_string();
            race_date = val_str(race.get("date")).to_string();
            for r in race
                .get("Results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let drv = r.get("Driver").unwrap_or(&Value::Null);
                let cons = r.get("Constructor").unwrap_or(&Value::Null);
                let team_en = val_str(cons.get("name"));
                let (team_cn, team_color) = translate_f1_team(team_en);
                let given = val_str(drv.get("givenName"));
                let family = val_str(drv.get("familyName"));
                let code = {
                    let c = val_str(drv.get("code"));
                    if c.is_empty() {
                        family.chars().take(3).collect::<String>().to_uppercase()
                    } else {
                        c.to_string()
                    }
                };
                let time_str = {
                    let t = val_str(r.pointer("/Time/time"));
                    if t.is_empty() { val_str(r.get("status")) } else { t }
                };
                let num = {
                    let n = val_str(r.get("number"));
                    if n.is_empty() { val_str(drv.get("permanentNumber")) } else { n }
                };
                race_results.push(json!({
                    "position": val_i64(r.get("position")),
                    "code": code,
                    "number": num,
                    "driver_cn": translate_f1_driver(given, family),
                    "driver_en": format!("{given} {family}").trim(),
                    "team_cn": team_cn,
                    "team_en": team_en,
                    "team_color": team_color,
                    "time": time_str,
                    "points": val_f64(r.get("points")),
                    "grid": val_i64(r.get("grid")),
                }));
            }
        }

        let mut broadcast_lines = Vec::new();
        if !race_results.is_empty() {
            let podium: Vec<String> = race_results
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, x)| {
                    format!(
                        "第{}名{}（{}）",
                        i + 1,
                        val_str(x.get("driver_cn")),
                        val_str(x.get("team_cn"))
                    )
                })
                .collect();
            broadcast_lines.push(format!(
                "F1 {season_used}赛季{race_cn}完赛：前三名为{}。",
                podium.join("、")
            ));
        }
        if !driver_standings.is_empty() {
            let top3: Vec<String> = driver_standings
                .iter()
                .take(3)
                .map(|d| {
                    format!(
                        "{}（{}分）",
                        val_str(d.get("driver_cn")),
                        fmt_pts(val_f64(d.get("points")))
                    )
                })
                .collect();
            broadcast_lines.push(format!("F1 {season_used}赛季车手积分榜前三：{}。", top3.join("、")));
        }
        if !constructor_standings.is_empty() {
            let top3: Vec<String> = constructor_standings
                .iter()
                .take(3)
                .map(|c| {
                    format!(
                        "{}（{}分）",
                        val_str(c.get("team_cn")),
                        fmt_pts(val_f64(c.get("points")))
                    )
                })
                .collect();
            broadcast_lines.push(format!("F1 {season_used}赛季车队积分榜前三：{}。", top3.join("、")));
        }

        let active_this_week = is_within_days(&race_date, days, now.date_naive());
        let status_note = if active_this_week {
            format!(
                "{season_used}赛季 · {race_cn} · {}位车手/{}车队",
                driver_standings.len(),
                constructor_standings.len()
            )
        } else {
            let d_show = if race_date.is_empty() { "-" } else { &race_date };
            format!(
                "本周休赛（最近一站 {d_show}）· {}车手/{}车队",
                driver_standings.len(),
                constructor_standings.len()
            )
        };

        let last_race = json!({
            "season": season_used,
            "round": race_round,
            "race_cn": race_cn,
            "race_en": race_en,
            "circuit": circuit,
            "date": race_date,
            "results": race_results,
        });

        let data = json!({
            "season": season_used,
            "active_this_week": active_this_week,
            "latest_event_date": race_date,
            "last_race": last_race,
            "driver_standings": driver_standings,
            "constructor_standings": constructor_standings,
            "broadcast_lines": if active_this_week { broadcast_lines.clone() } else { Vec::new() },
            "all_broadcast_lines": broadcast_lines,
        });
        let st = json!({
            "sport": "F1",
            "ok": true,
            "active_this_week": active_this_week,
            "latest_event_date": race_date,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": status_note,
            "error": "",
        });
        Ok((data, st))
    }
    .await;

    match res {
        Ok(pair) => pair,
        Err(err) => (
            json!({
                "season": season_used,
                "active_this_week": false,
                "latest_event_date": "",
                "last_race": { "results": [] },
                "driver_standings": [],
                "constructor_standings": [],
                "broadcast_lines": [],
                "all_broadcast_lines": [],
            }),
            json!({
                "sport": "F1",
                "ok": false,
                "active_this_week": false,
                "latest_event_date": "",
                "elapsed_ms": t0.elapsed().as_millis() as u64,
                "detail": "",
                "error": err,
            }),
        ),
    }
}

// =============================================================================
// 2. NBA
// =============================================================================
async fn fetch_nba(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());
    let span = days.clamp(1, 10);
    let date_strs: Vec<String> = (0..span)
        .map(|i| (now - chrono::Duration::days(i)).format("%Y%m%d").to_string())
        .collect();

    let futs = date_strs.iter().map(|ds| {
        let c = client.clone();
        let ds_c = ds.clone();
        async move {
            let url = format!(
                "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard?dates={ds_c}"
            );
            (ds_c, get_json(&c, &url, None).await)
        }
    });
    let day_results = join_all(futs).await;

    let mut games: Vec<Value> = Vec::new();
    let mut stars: Vec<Value> = Vec::new();
    let mut any_ok = false;
    let mut last_err = String::new();

    for (ds, r) in day_results {
        let data = match r {
            Ok(v) => {
                any_ok = true;
                v
            }
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let date_fmt = format!("{}-{}-{}", &ds[0..4], &ds[4..6], &ds[6..8]);
        for ev in data.get("events").and_then(Value::as_array).into_iter().flatten() {
            let Some(comp) = ev.pointer("/competitions/0") else { continue };
            if !comp
                .pointer("/status/type/completed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(comps) = comp.get("competitors").and_then(Value::as_array) else { continue };
            if comps.len() < 2 {
                continue;
            }
            let home = comps
                .iter()
                .find(|c| val_str(c.get("homeAway")) == "home")
                .unwrap_or(&comps[0]);
            let away = comps
                .iter()
                .find(|c| val_str(c.get("homeAway")) == "away")
                .unwrap_or(&comps[1]);

            let h_en = val_str(home.pointer("/team/displayName"));
            let a_en = val_str(away.pointer("/team/displayName"));
            let (h_cn, h_color) = translate_nba_team(h_en);
            let (a_cn, a_color) = translate_nba_team(a_en);
            let h_score = val_i64(home.get("score"));
            let a_score = val_i64(away.get("score"));

            let mut game_mvp: Value = Value::Null;
            let mut best_pts: f64 = -1.0;

            for (side, team_cn, team_color, opp_cn) in [
                (home, &h_cn, &h_color, &a_cn),
                (away, &a_cn, &a_color, &h_cn),
            ] {
                let mut side_stats: HashMap<&str, (String, String)> = HashMap::new();
                for ldr in side.get("leaders").and_then(Value::as_array).into_iter().flatten() {
                    let cat = {
                        let s = val_str(ldr.get("shortDisplayName"));
                        if s.is_empty() { val_str(ldr.get("name")) } else { s }.to_lowercase()
                    };
                    let Some(top) = ldr.pointer("/leaders/0") else { continue };
                    let pname = {
                        let d = val_str(top.pointer("/athlete/displayName"));
                        if d.is_empty() { val_str(top.pointer("/athlete/shortName")) } else { d }
                    };
                    if pname.is_empty() {
                        continue;
                    }
                    let dv = val_str(top.get("displayValue")).to_string();
                    if cat.contains("pts") || cat.contains("point") {
                        side_stats.insert("pts", (pname.to_string(), dv));
                    } else if cat.contains("reb") {
                        side_stats.insert("reb", (pname.to_string(), dv));
                    } else if cat.contains("ast") || cat.contains("assist") {
                        side_stats.insert("ast", (pname.to_string(), dv));
                    }
                }
                if let Some((p_name, p_pts_str)) = side_stats.get("pts") {
                    let p_pts = p_pts_str.trim().parse::<f64>().unwrap_or(0.0);
                    let reb_str = side_stats
                        .get("reb")
                        .filter(|(n, _)| n == p_name)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    let ast_str = side_stats
                        .get("ast")
                        .filter(|(n, _)| n == p_name)
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    let perf = json!({
                        "player": p_name,
                        "team_cn": team_cn,
                        "team_color": team_color,
                        "opponent_cn": opp_cn,
                        "points": p_pts as i64,
                        "rebounds": reb_str,
                        "assists": ast_str,
                        "date": date_fmt,
                        "match_score": format!("{a_cn} {a_score}-{h_score} {h_cn}"),
                    });
                    if p_pts > best_pts {
                        best_pts = p_pts;
                        game_mvp = perf.clone();
                    }
                    stars.push(perf);
                }
            }

            let ev_id = {
                let id = val_str(ev.get("id"));
                if id.is_empty() { format!("{ds}-{a_en}-{h_en}") } else { id.to_string() }
            };
            games.push(json!({
                "id": ev_id,
                "date": date_fmt,
                "away_cn": a_cn,
                "away_en": a_en,
                "away_color": a_color,
                "away_score": a_score,
                "home_cn": h_cn,
                "home_en": h_en,
                "home_color": h_color,
                "home_score": h_score,
                "winner": if h_score >= a_score { "home" } else { "away" },
                "mvp": game_mvp,
            }));
        }
    }

    if !any_ok {
        return (
            json!({ "active_this_week": false, "latest_event_date": "", "games": [], "top_players": [], "broadcast_lines": [] }),
            json!({ "sport": "NBA", "ok": false, "active_this_week": false, "latest_event_date": "", "elapsed_ms": t0.elapsed().as_millis() as u64, "detail": "", "error": last_err }),
        );
    }

    games.sort_by(|a, b| {
        val_str(b.get("date"))
            .cmp(val_str(a.get("date")))
            .then_with(|| {
                (val_i64(b.get("home_score")) + val_i64(b.get("away_score")))
                    .cmp(&(val_i64(a.get("home_score")) + val_i64(a.get("away_score"))))
            })
    });

    stars.sort_by(|a, b| {
        val_i64(b.get("points"))
            .cmp(&val_i64(a.get("points")))
            .then_with(|| val_str(b.get("date")).cmp(val_str(a.get("date"))))
    });
    let mut seen_players = HashSet::new();
    let mut top_players = Vec::new();
    for sp in stars {
        let pname = val_str(sp.get("player")).to_string();
        if seen_players.insert(pname) {
            top_players.push(sp);
        }
    }

    let mut broadcast_lines = Vec::new();
    for g in games.iter().take(5) {
        let mvp_txt = g
            .get("mvp")
            .filter(|v| v.is_object())
            .map(|m| format!("，{}砍下{}分", val_str(m.get("player")), val_i64(m.get("points"))))
            .unwrap_or_default();
        let mmdd: String = val_str(g.get("date")).chars().skip(5).collect();
        let hs = val_i64(g.get("home_score"));
        let as_ = val_i64(g.get("away_score"));
        if hs >= as_ {
            broadcast_lines.push(format!(
                "NBA常规赛（{mmdd}）：{} {hs}-{as_} 力克{}{mvp_txt}。",
                val_str(g.get("home_cn")),
                val_str(g.get("away_cn"))
            ));
        } else {
            broadcast_lines.push(format!(
                "NBA常规赛（{mmdd}）：{}客场 {as_}-{hs} 击败{}{mvp_txt}。",
                val_str(g.get("away_cn")),
                val_str(g.get("home_cn"))
            ));
        }
    }

    let latest_date = games.first().map(|g| val_str(g.get("date")).to_string()).unwrap_or_default();
    let active_this_week = !games.is_empty();
    let detail = format!("近{days}天 {}场赛果 · {}位焦点球员", games.len(), top_players.len());
    games.truncate(24);
    top_players.truncate(20);

    (
        json!({
            "active_this_week": active_this_week,
            "latest_event_date": latest_date,
            "games": games,
            "top_players": top_players,
            "broadcast_lines": broadcast_lines,
        }),
        json!({
            "sport": "NBA",
            "ok": true,
            "active_this_week": active_this_week,
            "latest_event_date": latest_date,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": detail,
            "error": "",
        }),
    )
}

fn extract_soccer_scorers(comp: &Value) -> Vec<String> {
    let mut scorers = Vec::new();
    for d in comp.get("details").and_then(Value::as_array).into_iter().flatten() {
        if !d.get("scoringPlay").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let clk = val_str(d.pointer("/clock/displayValue"));
        let pname = val_str(d.pointer("/athletesInvolved/0/athlete/displayName"));
        if !pname.is_empty() {
            scorers.push(format!("{pname} {clk}").trim().to_string());
            if scorers.len() >= 4 {
                break;
            }
        }
    }
    scorers
}

// =============================================================================
// 3. UEFA Champions League
// =============================================================================
async fn fetch_ucl(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());
    let mut candidate_dates = Vec::new();
    for i in 0..42 {
        let dt = now - chrono::Duration::days(i);
        let wd = dt.weekday().num_days_from_monday(); // Tue=1, Wed=2, Thu=3, Sat=5 (UCL Final!)
        if matches!(wd, 1..=3 | 5) {
            candidate_dates.push(dt.format("%Y%m%d").to_string());
            if candidate_dates.len() >= 18 {
                break;
            }
        }
    }

    let futs = candidate_dates.iter().map(|ds| {
        let c = client.clone();
        let ds_c = ds.clone();
        async move {
            let url = format!(
                "https://site.api.espn.com/apis/site/v2/sports/soccer/uefa.champions/scoreboard?dates={ds_c}"
            );
            (ds_c, get_json(&c, &url, None).await)
        }
    });
    let res_all = join_all(futs).await;

    let mut by_date: HashMap<String, Vec<Value>> = HashMap::new();
    let mut any_ok = false;
    let mut last_err = String::new();

    for (ds, r) in res_all {
        let data = match r {
            Ok(v) => {
                any_ok = true;
                v
            }
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let date_fmt = format!("{}-{}-{}", &ds[0..4], &ds[4..6], &ds[6..8]);
        let mut day_matches = Vec::new();
        for ev in data.get("events").and_then(Value::as_array).into_iter().flatten() {
            let Some(comp) = ev.pointer("/competitions/0") else { continue };
            if !comp
                .pointer("/status/type/completed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(comps) = comp.get("competitors").and_then(Value::as_array) else { continue };
            if comps.len() < 2 {
                continue;
            }
            let home = comps.iter().find(|c| val_str(c.get("homeAway")) == "home").unwrap_or(&comps[0]);
            let away = comps.iter().find(|c| val_str(c.get("homeAway")) == "away").unwrap_or(&comps[1]);
            let h_en = val_str(home.pointer("/team/displayName"));
            let a_en = val_str(away.pointer("/team/displayName"));
            let (h_cn, h_color) = translate_ucl_club(h_en);
            let (a_cn, a_color) = translate_ucl_club(a_en);
            let h_score = val_i64(home.get("score"));
            let a_score = val_i64(away.get("score"));
            let scorers = extract_soccer_scorers(comp);
            let ev_id = {
                let id = val_str(ev.get("id"));
                if id.is_empty() { format!("{ds}-{h_en}-{a_en}") } else { id.to_string() }
            };
            day_matches.push(json!({
                "id": ev_id,
                "date": date_fmt,
                "home_cn": h_cn,
                "home_en": h_en,
                "home_color": h_color,
                "home_score": h_score,
                "away_cn": a_cn,
                "away_en": a_en,
                "away_color": a_color,
                "away_score": a_score,
                "scorers": scorers,
            }));
        }
        if !day_matches.is_empty() {
            by_date.insert(date_fmt, day_matches);
        }
    }

    if !any_ok {
        return (
            json!({ "active_this_week": false, "latest_event_date": "", "latest_matchday": "", "matches": [], "broadcast_lines": [] }),
            json!({ "sport": "欧冠", "ok": false, "active_this_week": false, "latest_event_date": "", "elapsed_ms": t0.elapsed().as_millis() as u64, "detail": "", "error": last_err }),
        );
    }

    let mut sorted_dates: Vec<String> = by_date.keys().cloned().collect();
    sorted_dates.sort_by(|a, b| b.cmp(a));
    let latest_matchday = sorted_dates.first().cloned().unwrap_or_default();
    let mut matches = Vec::new();
    for d in sorted_dates.iter().take(2) {
        if let Some(mut list) = by_date.remove(d) {
            matches.append(&mut list);
        }
    }
    matches.sort_by(|a, b| {
        val_str(b.get("date"))
            .cmp(val_str(a.get("date")))
            .then_with(|| {
                (val_i64(b.get("home_score")) + val_i64(b.get("away_score")))
                    .cmp(&(val_i64(a.get("home_score")) + val_i64(a.get("away_score"))))
            })
    });

    let mut broadcast_lines = Vec::new();
    for m in matches.iter().take(5) {
        let sc: Vec<&str> = m
            .get("scorers")
            .and_then(Value::as_array)
            .map(|a| a.iter().take(2).filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let sc_txt = if sc.is_empty() {
            String::new()
        } else {
            format!("（进球：{}）", sc.join("、"))
        };
        let mmdd: String = val_str(m.get("date")).chars().skip(5).collect();
        broadcast_lines.push(format!(
            "欧冠（{mmdd}）：{} {}-{} {}{sc_txt}。",
            val_str(m.get("home_cn")),
            val_i64(m.get("home_score")),
            val_i64(m.get("away_score")),
            val_str(m.get("away_cn"))
        ));
    }

    let active_this_week = is_within_days(&latest_matchday, days, now.date_naive());
    let detail = if active_this_week {
        format!("近{days}天比赛日 {latest_matchday} · {}场赛果", matches.len())
    } else {
        let d_show = if latest_matchday.is_empty() { "-" } else { &latest_matchday };
        format!("本周无赛（最近比赛日 {d_show}）")
    };
    matches.truncate(18);

    (
        json!({
            "active_this_week": active_this_week,
            "latest_event_date": latest_matchday,
            "latest_matchday": latest_matchday,
            "matches": matches,
            "broadcast_lines": if active_this_week { broadcast_lines } else { Vec::new() },
        }),
        json!({
            "sport": "欧冠",
            "ok": true,
            "active_this_week": active_this_week,
            "latest_event_date": latest_matchday,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": detail,
            "error": "",
        }),
    )
}

// =============================================================================
// 4. League of Legends Esports
// =============================================================================
async fn fetch_lol(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());

    let res: Result<(Value, Value), String> = async {
        let (sched_r, teams_r) = tokio::join!(
            get_json(
                &client,
                "https://esports-api.lolesports.com/persisted/gw/getSchedule?hl=zh-CN",
                Some(LOL_API_KEY)
            ),
            get_json(
                &client,
                "https://esports-api.lolesports.com/persisted/gw/getTeams?hl=zh-CN",
                Some(LOL_API_KEY)
            ),
        );
        let sched_json = sched_r?;
        let teams_json = teams_r?;

        let mut matches = Vec::new();
        for ev in sched_json
            .pointer("/data/schedule/events")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if val_str(ev.get("state")) != "completed" {
                continue;
            }
            let Some(tms) = ev.pointer("/match/teams").and_then(Value::as_array) else { continue };
            if tms.len() < 2 {
                continue;
            }
            let (t1, t2) = (&tms[0], &tms[1]);
            let c1 = {
                let c = val_str(t1.get("code"));
                if c.is_empty() { val_str(t1.get("name")).chars().take(4).collect() } else { c.to_string() }
            };
            let c2 = {
                let c = val_str(t2.get("code"));
                if c.is_empty() { val_str(t2.get("name")).chars().take(4).collect() } else { c.to_string() }
            };
            let w1 = val_i64(t1.pointer("/result/gameWins"));
            let w2 = val_i64(t2.pointer("/result/gameWins"));
            let league = {
                let l = val_str(ev.pointer("/league/name"));
                if l.is_empty() { "LoL" } else { l }
            };
            let start_iso = val_str(ev.get("startTime"));
            let date_str: String = start_iso.chars().take(10).collect();

            let t1_name = {
                let n = val_str(t1.get("name"));
                if n.is_empty() { c1.as_str() } else { n }
            };
            let t2_name = {
                let n = val_str(t2.get("name"));
                if n.is_empty() { c2.as_str() } else { n }
            };
            matches.push(json!({
                "date": date_str,
                "league": league,
                "team1_name": t1_name,
                "team1_code": c1,
                "team1_color": lol_team_color(&c1, "#38BDF8"),
                "team1_score": w1,
                "team2_name": t2_name,
                "team2_code": c2,
                "team2_color": lol_team_color(&c2, "#F59E0B"),
                "team2_score": w2,
                "winner": if w1 >= w2 { "team1" } else { "team2" },
            }));
        }
        matches.sort_by(|a, b| val_str(b.get("date")).cmp(val_str(a.get("date"))));

        let priority_codes = ["BLG", "TES", "AL", "JDG", "WBG", "IG", "T1", "GEN", "HLE", "DK", "KT", "LNG"];
        let role_rank = |r: &str| -> usize {
            match r {
                "top" => 0,
                "jungle" => 1,
                "mid" => 2,
                "bottom" => 3,
                "support" => 4,
                _ => 9,
            }
        };

        let mut rosters = Vec::new();
        for t in teams_json
            .pointer("/data/teams")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let league = val_str(t.pointer("/homeLeague/name"));
            let Some(players) = t.get("players").and_then(Value::as_array) else { continue };
            if (league != "LPL" && league != "LCK") || players.len() < 5 {
                continue;
            }
            let code = val_str(t.get("code"));
            let mut sorted_p: Vec<&Value> = players.iter().collect();
            sorted_p.sort_by_key(|p| role_rank(&val_str(p.get("role")).to_lowercase()));
            let mut seen_roles = HashSet::new();
            let mut lineup = Vec::new();
            for p in sorted_p {
                let rk = val_str(p.get("role")).to_lowercase();
                if role_rank(&rk) < 5 && seen_roles.insert(rk.clone()) {
                    lineup.push(json!({
                        "role_cn": translate_lol_role(&rk),
                        "role_en": rk,
                        "id": val_str(p.get("summonerName")),
                    }));
                }
            }
            if lineup.len() < 5 {
                continue;
            }
            let pri = priority_codes
                .iter()
                .position(|&c| c == code)
                .unwrap_or(99);
            let fb = if league == "LCK" { "#C89B3C" } else { "#E11D48" };
            let roster_name = {
                let n = val_str(t.get("name"));
                if n.is_empty() { code } else { n }
            };
            rosters.push(json!({
                "priority": pri,
                "league": league,
                "code": code,
                "name": roster_name,
                "color": lol_team_color(code, fb),
                "players": lineup,
            }));
        }
        rosters.sort_by(|a, b| {
            val_i64(a.get("priority"))
                .cmp(&val_i64(b.get("priority")))
                .then_with(|| val_str(a.get("league")).cmp(val_str(b.get("league"))))
                .then_with(|| val_str(a.get("name")).cmp(val_str(b.get("name"))))
        });

        let latest_date = matches.first().map(|m| val_str(m.get("date")).to_string()).unwrap_or_default();
        let week_matches: Vec<Value> = matches
            .iter()
            .filter(|m| is_within_days(val_str(m.get("date")), days, now.date_naive()))
            .cloned()
            .collect();
        let active_this_week = !week_matches.is_empty();
        let mut broadcast_lines = Vec::new();
        for m in week_matches.iter().take(4) {
            let mmdd: String = val_str(m.get("date")).chars().skip(5).collect();
            let s1 = val_i64(m.get("team1_score"));
            let s2 = val_i64(m.get("team2_score"));
            if s1 >= s2 {
                broadcast_lines.push(format!(
                    "英雄联盟 {}（{mmdd}）：{} {s1}-{s2} 战胜 {}。",
                    val_str(m.get("league")),
                    val_str(m.get("team1_code")),
                    val_str(m.get("team2_code"))
                ));
            } else {
                broadcast_lines.push(format!(
                    "英雄联盟 {}（{mmdd}）：{} {s2}-{s1} 战胜 {}。",
                    val_str(m.get("league")),
                    val_str(m.get("team2_code")),
                    val_str(m.get("team1_code"))
                ));
            }
        }
        let detail = if active_this_week {
            format!("近{days}天 {}场赛果 · {}支LPL/LCK战队", week_matches.len(), rosters.len())
        } else {
            let d_show = if latest_date.is_empty() { "-" } else { &latest_date };
            format!("本周休赛（最近比赛 {d_show}）· {}支战队", rosters.len())
        };
        let mut out_matches = if active_this_week { week_matches } else { matches };
        out_matches.truncate(20);
        rosters.truncate(16);

        Ok((
            json!({
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "matches": out_matches,
                "rosters": rosters,
                "broadcast_lines": if active_this_week { broadcast_lines } else { Vec::new() },
            }),
            json!({
                "sport": "英雄联盟",
                "ok": true,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "elapsed_ms": t0.elapsed().as_millis() as u64,
                "detail": detail,
                "error": "",
            }),
        ))
    }
    .await;

    match res {
        Ok(pair) => pair,
        Err(err) => (
            json!({ "active_this_week": false, "latest_event_date": "", "matches": [], "rosters": [], "broadcast_lines": [] }),
            json!({ "sport": "英雄联盟", "ok": false, "active_this_week": false, "latest_event_date": "", "elapsed_ms": t0.elapsed().as_millis() as u64, "detail": "", "error": err }),
        ),
    }
}

// =============================================================================
// 5. Premier League (英超)
// =============================================================================
async fn fetch_epl(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());
    let span = days.clamp(1, 14);
    let date_strs: Vec<String> = (0..span)
        .map(|i| (now - chrono::Duration::days(i)).format("%Y%m%d").to_string())
        .collect();

    let st_fut = get_json(
        &client,
        "https://site.api.espn.com/apis/v2/sports/soccer/eng.1/standings",
        None,
    );
    let day_futs = join_all(date_strs.iter().map(|ds| {
        let c = client.clone();
        let ds_c = ds.clone();
        async move {
            let url = format!(
                "https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/scoreboard?dates={ds_c}"
            );
            (ds_c, get_json(&c, &url, None).await)
        }
    }));

    let (st_res, day_res) = tokio::join!(st_fut, day_futs);

    let mut standings = Vec::new();
    let mut season_name = String::new();
    let mut standings_ok = false;
    let mut err_msg = String::new();

    match st_res {
        Ok(st_json) => {
            standings_ok = true;
            if let Some(ch) = st_json.pointer("/children/0") {
                season_name = {
                    let s = val_str(ch.get("name"));
                    if s.is_empty() { "Premier League".into() } else { s.to_string() }
                };
                for entry in ch
                    .pointer("/standings/entries")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let t_en = val_str(entry.pointer("/team/displayName"));
                    let (t_cn, t_color) = translate_ucl_club(t_en);
                    let mut smap: HashMap<&str, &str> = HashMap::new();
                    for s in entry.get("stats").and_then(Value::as_array).into_iter().flatten() {
                        smap.insert(val_str(s.get("name")), val_str(s.get("displayValue")));
                    }
                    let pos = smap.get("rank").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
                    let pts = smap
                        .get("points")
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.0) as i64;
                    standings.push(json!({
                        "position": pos,
                        "team_cn": t_cn,
                        "team_en": t_en,
                        "team_color": t_color,
                        "played": smap.get("gamesPlayed").copied().unwrap_or("0"),
                        "record": smap.get("overall").copied().unwrap_or(""),
                        "gd": smap.get("pointDifferential").copied().unwrap_or("0"),
                        "points": pts,
                    }));
                }
                standings.sort_by_key(|x| val_i64(x.get("position")));
            }
        }
        Err(e) => err_msg = e,
    }

    let mut matches = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut any_day_ok = false;

    for (ds, r) in day_res {
        let Ok(data) = r else { continue };
        any_day_ok = true;
        let date_fmt = format!("{}-{}-{}", &ds[0..4], &ds[4..6], &ds[6..8]);
        for ev in data.get("events").and_then(Value::as_array).into_iter().flatten() {
            let ev_id = val_str(ev.get("id")).to_string();
            if !ev_id.is_empty() && seen_ids.contains(&ev_id) {
                continue;
            }
            let Some(comp) = ev.pointer("/competitions/0") else { continue };
            if !comp
                .pointer("/status/type/completed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(comps) = comp.get("competitors").and_then(Value::as_array) else { continue };
            if comps.len() < 2 {
                continue;
            }
            if !ev_id.is_empty() {
                seen_ids.insert(ev_id.clone());
            }
            let home = comps.iter().find(|c| val_str(c.get("homeAway")) == "home").unwrap_or(&comps[0]);
            let away = comps.iter().find(|c| val_str(c.get("homeAway")) == "away").unwrap_or(&comps[1]);
            let (h_cn, h_color) = translate_ucl_club(val_str(home.pointer("/team/displayName")));
            let (a_cn, a_color) = translate_ucl_club(val_str(away.pointer("/team/displayName")));
            let h_score = val_i64(home.get("score"));
            let a_score = val_i64(away.get("score"));
            let scorers = extract_soccer_scorers(comp);
            matches.push(json!({
                "id": ev_id,
                "date": date_fmt,
                "home_cn": h_cn,
                "home_color": h_color,
                "home_score": h_score,
                "away_cn": a_cn,
                "away_color": a_color,
                "away_score": a_score,
                "scorers": scorers,
            }));
        }
    }

    if !standings_ok && !any_day_ok {
        return (
            json!({ "season": "", "active_this_week": false, "latest_event_date": "", "standings": [], "matches": [], "broadcast_lines": [] }),
            json!({ "sport": "英超", "ok": false, "active_this_week": false, "latest_event_date": "", "elapsed_ms": t0.elapsed().as_millis() as u64, "detail": "", "error": err_msg }),
        );
    }

    matches.sort_by(|a, b| {
        val_str(b.get("date"))
            .cmp(val_str(a.get("date")))
            .then_with(|| {
                (val_i64(b.get("home_score")) + val_i64(b.get("away_score")))
                    .cmp(&(val_i64(a.get("home_score")) + val_i64(a.get("away_score"))))
            })
    });

    let mut broadcast_lines = Vec::new();
    if !standings.is_empty() {
        let top3: Vec<String> = standings
            .iter()
            .take(3)
            .map(|x| format!("{}（{}分）", val_str(x.get("team_cn")), val_i64(x.get("points"))))
            .collect();
        broadcast_lines.push(format!("英超积分榜前三：{}。", top3.join("、")));
    }
    for m in matches.iter().take(4) {
        let sc: Vec<&str> = m
            .get("scorers")
            .and_then(Value::as_array)
            .map(|a| a.iter().take(2).filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let sc_txt = if sc.is_empty() { String::new() } else { format!("（进球：{}）", sc.join("、")) };
        let mmdd: String = val_str(m.get("date")).chars().skip(5).collect();
        broadcast_lines.push(format!(
            "英超（{mmdd}）：{} {}-{} {}{sc_txt}。",
            val_str(m.get("home_cn")),
            val_i64(m.get("home_score")),
            val_i64(m.get("away_score")),
            val_str(m.get("away_cn"))
        ));
    }

    let latest_date = matches.first().map(|m| val_str(m.get("date")).to_string()).unwrap_or_default();
    let active_this_week = !matches.is_empty();
    let detail = format!("近{days}天 {}场赛果 · {}队积分榜", matches.len(), standings.len());
    standings.truncate(20);
    matches.truncate(16);

    (
        json!({
            "season": season_name,
            "active_this_week": active_this_week,
            "latest_event_date": latest_date,
            "standings": standings,
            "matches": matches,
            "broadcast_lines": if active_this_week { broadcast_lines } else { Vec::new() },
        }),
        json!({
            "sport": "英超",
            "ok": true,
            "active_this_week": active_this_week,
            "latest_event_date": latest_date,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": detail,
            "error": "",
        }),
    )
}

// =============================================================================
// 6. VALORANT / VCT
// =============================================================================
fn vlr_eta_within_days(eta: &str, days: i64) -> bool {
    static UNIT_RE: OnceLock<Regex> = OnceLock::new();
    static W_RE: OnceLock<Regex> = OnceLock::new();
    static D_RE: OnceLock<Regex> = OnceLock::new();
    let s = eta.trim().to_lowercase();
    if s.is_empty() || s.contains("mo") || s.contains('y') {
        return false;
    }
    let unit_re = UNIT_RE.get_or_init(|| Regex::new(r"\d+\s*[wdhm]").expect("unit re"));
    if !unit_re.is_match(&s) {
        return false;
    }
    let w_re = W_RE.get_or_init(|| Regex::new(r"(\d+)\s*w").expect("w re"));
    let d_re = D_RE.get_or_init(|| Regex::new(r"(\d+)\s*d").expect("d re"));
    let w = w_re.captures(&s).and_then(|c| c[1].parse::<i64>().ok()).unwrap_or(0);
    let d = d_re.captures(&s).and_then(|c| c[1].parse::<i64>().ok()).unwrap_or(0);
    w * 7 + d <= days
}

async fn fetch_valorant(client: Client, days: i64) -> (Value, Value) {
    static POS_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_RE: OnceLock<Regex> = OnceLock::new();
    static RAT_RE: OnceLock<Regex> = OnceLock::new();
    static MATCH_RE: OnceLock<Regex> = OnceLock::new();
    static TEAM_RE: OnceLock<Regex> = OnceLock::new();
    static SCORE_RE: OnceLock<Regex> = OnceLock::new();
    static EVENT_RE: OnceLock<Regex> = OnceLock::new();
    static ETA_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();

    let t0 = Instant::now();
    let res: Result<(Value, Value), String> = async {
        let (rank_r, res_r) = tokio::join!(
            get_text(&client, "https://www.vlr.gg/rankings/china", None),
            get_text(&client, "https://www.vlr.gg/matches/results", None),
        );
        let rank_html = rank_r?;
        let res_html = res_r?;

        let pos_re = POS_RE.get_or_init(|| Regex::new(r#"class="rank-item-rank-num"[^>]*>\s*(\d+)\s*<"#).expect("pos re"));
        let img_re = IMG_RE.get_or_init(|| Regex::new(r#"<img[^>]+alt="([^"]+)""#).expect("img re"));
        let rat_re = RAT_RE.get_or_init(|| Regex::new(r#"class="rank-item-rating"[^>]*>\s*(\d+)\s*<"#).expect("rat re"));
        let match_re = MATCH_RE.get_or_init(|| Regex::new(r#"(?s)<a href="/\d+/[^"]+" class="wf-module-item match-item.*?</a>"#).expect("match re"));
        let team_re = TEAM_RE.get_or_init(|| Regex::new(r#"(?s)class="text-of"[^>]*>(.*?)</div>"#).expect("team re"));
        let score_re = SCORE_RE.get_or_init(|| Regex::new(r#"(?s)class="match-item-vs-team-score[^"]*"[^>]*>(.*?)</div>"#).expect("score re"));
        let event_re = EVENT_RE.get_or_init(|| Regex::new(r#"(?s)class="match-item-event[^"]*"[^>]*>(.*?)</div>"#).expect("event re"));
        let eta_re = ETA_RE.get_or_init(|| Regex::new(r#"(?s)class="ml-eta[^"]*"[^>]*>(.*?)</div>"#).expect("eta re"));
        let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("tag re"));
        let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("ws re"));

        let strip_html = |s: &str| -> String {
            let no_tag = tag_re.replace_all(s, " ");
            let dec = html_escape::decode_html_entities(&no_tag);
            ws_re.replace_all(&dec, " ").trim().to_string()
        };

        let mut rankings = Vec::new();
        for blk in rank_html.split(r#"<div class="rank-item wf-card fc-flex">"#).skip(1) {
            let (Some(mp), Some(mt), Some(mr)) = (pos_re.captures(blk), img_re.captures(blk), rat_re.captures(blk)) else {
                continue;
            };
            let pos = mp[1].parse::<i64>().unwrap_or(0);
            let rating = mr[1].parse::<i64>().unwrap_or(0);
            let t_en = html_escape::decode_html_entities(&mt[1]).trim().to_string();
            let (t_cn, t_color) = translate_vct_team(&t_en);
            rankings.push(json!({
                "position": pos,
                "team_cn": t_cn,
                "team_en": t_en,
                "team_color": t_color,
                "rating": rating,
            }));
            if rankings.len() >= 15 {
                break;
            }
        }

        let mut matches = Vec::new();
        for m in match_re.find_iter(&res_html).take(24) {
            let blk = m.as_str();
            let t_names: Vec<String> = team_re.captures_iter(blk).map(|c| strip_html(&c[1])).collect();
            let t_scores: Vec<String> = score_re.captures_iter(blk).map(|c| strip_html(&c[1])).collect();
            if t_names.len() < 2 || t_scores.len() < 2 {
                continue;
            }
            let (Ok(s1), Ok(s2)) = (t_scores[0].parse::<i64>(), t_scores[1].parse::<i64>()) else {
                continue;
            };
            let ev_name: String = event_re
                .captures(blk)
                .map(|c| strip_html(&c[1]))
                .unwrap_or_else(|| "VCT".into())
                .chars()
                .take(38)
                .collect();
            let eta_str = eta_re.captures(blk).map(|c| strip_html(&c[1])).unwrap_or_default();
            let in_week = vlr_eta_within_days(&eta_str, days);
            let (n1_cn, c1) = translate_vct_team(&t_names[0]);
            let (n2_cn, c2) = translate_vct_team(&t_names[1]);
            matches.push(json!({
                "event": ev_name,
                "eta": eta_str,
                "within_week": in_week,
                "team1_name": n1_cn,
                "team1_color": c1,
                "team1_score": s1,
                "team2_name": n2_cn,
                "team2_color": c2,
                "team2_score": s2,
                "winner": if s1 >= s2 { "team1" } else { "team2" },
            }));
            if matches.len() >= 16 {
                break;
            }
        }

        let week_matches: Vec<Value> = matches
            .iter()
            .filter(|m| m.get("within_week").and_then(Value::as_bool).unwrap_or(false))
            .cloned()
            .collect();
        let active_this_week = !week_matches.is_empty();
        let mut broadcast_lines = Vec::new();
        if !rankings.is_empty() && active_this_week {
            let top3: Vec<String> = rankings
                .iter()
                .take(3)
                .map(|r| format!("{}（{}分）", val_str(r.get("team_cn")), val_i64(r.get("rating"))))
                .collect();
            broadcast_lines.push(format!("无畏契约 CN 赛区战队实力榜前三：{}。", top3.join("、")));
        }
        let chosen = if active_this_week { &week_matches } else { &matches };
        for m in chosen.iter().take(3) {
            let s1 = val_i64(m.get("team1_score"));
            let s2 = val_i64(m.get("team2_score"));
            if s1 >= s2 {
                broadcast_lines.push(format!(
                    "无畏契约（{}）：{} {s1}-{s2} 战胜 {}。",
                    val_str(m.get("event")),
                    val_str(m.get("team1_name")),
                    val_str(m.get("team2_name"))
                ));
            } else {
                broadcast_lines.push(format!(
                    "无畏契约（{}）：{} {s2}-{s1} 战胜 {}。",
                    val_str(m.get("event")),
                    val_str(m.get("team2_name")),
                    val_str(m.get("team1_name"))
                ));
            }
        }

        let latest_eta = week_matches
            .first()
            .or_else(|| matches.first())
            .map(|m| val_str(m.get("eta")).to_string())
            .unwrap_or_default();
        let detail = if active_this_week {
            format!("近{days}天 {}场赛果 · CN赛区 {}支战队", week_matches.len(), rankings.len())
        } else {
            format!("本周无大赛（CN赛区 {}支战队榜）", rankings.len())
        };

        Ok((
            json!({
                "active_this_week": active_this_week,
                "latest_event_date": latest_eta,
                "rankings": rankings,
                "matches": if active_this_week { week_matches } else { matches },
                "broadcast_lines": if active_this_week { broadcast_lines } else { Vec::new() },
            }),
            json!({
                "sport": "无畏契约",
                "ok": true,
                "active_this_week": active_this_week,
                "latest_event_date": if active_this_week { latest_eta } else { String::new() },
                "elapsed_ms": t0.elapsed().as_millis() as u64,
                "detail": detail,
                "error": "",
            }),
        ))
    }
    .await;

    match res {
        Ok(pair) => pair,
        Err(err) => (
            json!({ "active_this_week": false, "latest_event_date": "", "rankings": [], "matches": [], "broadcast_lines": [] }),
            json!({ "sport": "无畏契约", "ok": false, "active_this_week": false, "latest_event_date": "", "elapsed_ms": t0.elapsed().as_millis() as u64, "detail": "", "error": err }),
        ),
    }
}

// =============================================================================
// 7. Reserved Major Events: Olympics & World Cup
// =============================================================================
fn fetch_olympics(days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now_date = Utc::now().with_timezone(&local_tz()).date_naive();
    let upcoming = [
        ("2028 洛杉矶夏季奥运会", "2028-07-14", "2028-07-30", "夏奥会", "美国·洛杉矶"),
        ("2030 法国阿尔卑斯冬奥会", "2030-02-01", "2030-02-17", "冬奥会", "法国·阿尔卑斯"),
        ("2032 布里斯班夏季奥运会", "2032-07-23", "2032-08-08", "夏奥会", "澳大利亚·布里斯班"),
    ];
    let mut next_ev = upcoming[0];
    let mut active_this_week = false;
    let mut days_until: i64 = 0;

    for ev in upcoming {
        let s_dt = NaiveDate::parse_from_str(ev.1, "%Y-%m-%d").unwrap_or(now_date);
        let e_dt = NaiveDate::parse_from_str(ev.2, "%Y-%m-%d").unwrap_or(now_date);
        if now_date >= s_dt - chrono::Duration::days(2) && now_date <= e_dt + chrono::Duration::days(days) {
            next_ev = ev;
            active_this_week = true;
            days_until = (s_dt - now_date).num_days().max(0);
            break;
        }
        if s_dt > now_date {
            next_ev = ev;
            days_until = (s_dt - now_date).num_days();
            break;
        }
    }

    let upcoming_list: Vec<Value> = upcoming
        .iter()
        .map(|&(n, s, _, k, h)| json!({ "name": n, "start_date": s, "kind": k, "host": h }))
        .collect();

    (
        json!({
            "reserved": true,
            "active_this_week": active_this_week,
            "next_event": {
                "name": next_ev.0,
                "start_date": next_ev.1,
                "end_date": next_ev.2,
                "kind": next_ev.3,
                "host": next_ev.4,
                "days_until": days_until,
            },
            "upcoming_list": upcoming_list,
            "medals": [],
            "broadcast_lines": [],
        }),
        json!({
            "sport": "奥运会/冬奥",
            "ok": true,
            "active_this_week": active_this_week,
            "reserved": true,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": format!("专题预留 · 距{}还有 {days_until} 天", next_ev.0),
            "error": "",
        }),
    )
}

async fn fetch_worldcup(client: Client, days: i64) -> (Value, Value) {
    let t0 = Instant::now();
    let now = Utc::now().with_timezone(&local_tz());
    let span = days.clamp(1, 7);
    let date_strs: Vec<String> = (0..span)
        .map(|i| (now - chrono::Duration::days(i)).format("%Y%m%d").to_string())
        .collect();

    let res_all = join_all(date_strs.iter().map(|ds| {
        let c = client.clone();
        let ds_c = ds.clone();
        async move {
            let url = format!(
                "https://site.api.espn.com/apis/site/v2/sports/soccer/fifa.world/scoreboard?dates={ds_c}"
            );
            (ds_c, get_json(&c, &url, None).await)
        }
    }))
    .await;

    let mut matches = Vec::new();
    for (ds, r) in res_all {
        let Ok(data) = r else { continue };
        let date_fmt = format!("{}-{}-{}", &ds[0..4], &ds[4..6], &ds[6..8]);
        for ev in data.get("events").and_then(Value::as_array).into_iter().flatten() {
            let Some(comp) = ev.pointer("/competitions/0") else { continue };
            if !comp
                .pointer("/status/type/completed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let Some(comps) = comp.get("competitors").and_then(Value::as_array) else { continue };
            if comps.len() < 2 {
                continue;
            }
            let home = comps.iter().find(|c| val_str(c.get("homeAway")) == "home").unwrap_or(&comps[0]);
            let away = comps.iter().find(|c| val_str(c.get("homeAway")) == "away").unwrap_or(&comps[1]);
            let (h_cn, h_color) = translate_ucl_club(val_str(home.pointer("/team/displayName")));
            let (a_cn, a_color) = translate_ucl_club(val_str(away.pointer("/team/displayName")));
            matches.push(json!({
                "date": date_fmt,
                "home_cn": h_cn,
                "home_color": h_color,
                "home_score": val_i64(home.get("score")),
                "away_cn": a_cn,
                "away_color": a_color,
                "away_score": val_i64(away.get("score")),
                "scorers": extract_soccer_scorers(comp),
            }));
        }
    }
    matches.sort_by(|a, b| val_str(b.get("date")).cmp(val_str(a.get("date"))));

    let active_this_week = !matches.is_empty();
    let next_wc = NaiveDate::from_ymd_opt(2030, 6, 8).unwrap_or_else(|| now.date_naive());
    let days_until = (next_wc - now.date_naive()).num_days().max(0);
    let broadcast_lines: Vec<String> = matches
        .iter()
        .take(4)
        .map(|m| {
            let mmdd: String = val_str(m.get("date")).chars().skip(5).collect();
            format!(
                "世界杯（{mmdd}）：{} {}-{} {}。",
                val_str(m.get("home_cn")),
                val_i64(m.get("home_score")),
                val_i64(m.get("away_score")),
                val_str(m.get("away_cn"))
            )
        })
        .collect();
    let detail = if active_this_week {
        format!("近{days}天 {}场赛果", matches.len())
    } else {
        format!("专题预留 · 距2030世界杯还有 {days_until} 天")
    };
    matches.truncate(12);

    (
        json!({
            "reserved": true,
            "active_this_week": active_this_week,
            "next_event": {
                "name": "2030 国际足联世界杯",
                "start_date": "2030-06-08",
                "host": "西班牙 / 葡萄牙 / 摩洛哥（百年纪念赛）",
                "days_until": days_until,
            },
            "matches": matches,
            "broadcast_lines": broadcast_lines,
        }),
        json!({
            "sport": "世界杯",
            "ok": true,
            "active_this_week": active_this_week,
            "reserved": true,
            "elapsed_ms": t0.elapsed().as_millis() as u64,
            "detail": detail,
            "error": "",
        }),
    )
}

pub async fn fetch_all_sports(days: i64, proxy_url: &str) -> Value {
    let now = Utc::now().with_timezone(&local_tz());
    let client = build_client(proxy_url).unwrap_or_else(|_| build_client("").expect("fallback http"));

    let ((f1_d, f1_s), (nba_d, nba_s), (ucl_d, ucl_s), (epl_d, epl_s), (lol_d, lol_s), (val_d, val_s), (wc_d, wc_s)) = tokio::join!(
        fetch_f1(client.clone(), days),
        fetch_nba(client.clone(), days),
        fetch_ucl(client.clone(), days),
        fetch_epl(client.clone(), days),
        fetch_lol(client.clone(), days),
        fetch_valorant(client.clone(), days),
        fetch_worldcup(client.clone(), days),
    );
    let (oly_d, oly_s) = fetch_olympics(days);

    let mut all_lines: Vec<Value> = Vec::new();
    for d in [&f1_d, &nba_d, &ucl_d, &epl_d, &lol_d, &val_d, &wc_d] {
        if let Some(arr) = d.get("broadcast_lines").and_then(Value::as_array) {
            all_lines.extend(arr.iter().cloned());
        }
    }

    json!({
        "generated_at": now.format("%Y-%m-%d %H:%M:%S").to_string(),
        "days": days,
        "statuses": [f1_s, nba_s, ucl_s, epl_s, lol_s, val_s, oly_s, wc_s],
        "f1": f1_d,
        "nba": nba_d,
        "ucl": ucl_d,
        "epl": epl_d,
        "lol": lol_d,
        "val": val_d,
        "olympics": oly_d,
        "worldcup": wc_d,
        "broadcast_lines": all_lines,
    })
}
