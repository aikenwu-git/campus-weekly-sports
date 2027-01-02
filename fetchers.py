"""Concurrent fetchers for F1, NBA, UEFA Champions League, and LoL Esports structured data."""

from __future__ import annotations

import concurrent.futures
import html
import json
import re
import ssl
import time
import urllib.request
from datetime import datetime, timedelta, timezone
from typing import Any, Dict, List, Optional, Tuple

from translations import (
    LOL_TEAM_COLORS,
    translate_f1_driver,
    translate_f1_race,
    translate_f1_team,
    translate_lol_role,
    translate_nba_team,
    translate_ucl_club,
    translate_vct_team,
)

LOCAL_TZ = timezone(timedelta(hours=8))
SSL_CTX = ssl.create_default_context()
REQUEST_TIMEOUT = 10
USER_AGENT = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
    "AppleWebKit/537.36 (KHTML, like Gecko) "
    "Chrome/124.0.0.0 Safari/537.36"
)
LOL_API_KEY = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z"


def _http_get_text(
    url: str,
    proxy_url: str = "",
    extra_headers: Optional[Dict[str, str]] = None,
    timeout: int = REQUEST_TIMEOUT,
) -> str:
    handlers: List[urllib.request.BaseHandler] = [
        urllib.request.HTTPSHandler(context=SSL_CTX)
    ]
    if proxy_url and proxy_url.strip():
        p = proxy_url.strip()
        handlers.append(urllib.request.ProxyHandler({"http": p, "https": p}))
    opener = urllib.request.build_opener(*handlers)
    headers = {"User-Agent": USER_AGENT, "Accept": "application/json, text/html, application/xml, */*"}
    if extra_headers:
        headers.update(extra_headers)
    req = urllib.request.Request(url, headers=headers)
    with opener.open(req, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def _http_get_json(
    url: str,
    proxy_url: str = "",
    extra_headers: Optional[Dict[str, str]] = None,
    timeout: int = REQUEST_TIMEOUT,
) -> Any:
    return json.loads(_http_get_text(url, proxy_url=proxy_url, extra_headers=extra_headers, timeout=timeout))


def _is_within_days(date_str: str, days: int, now: datetime) -> bool:
    if not date_str or len(date_str) < 10:
        return False
    try:
        dt = datetime.strptime(date_str[:10], "%Y-%m-%d").replace(tzinfo=LOCAL_TZ)
        delta = (now.date() - dt.date()).days
        return -1 <= delta <= days
    except ValueError:
        return False


# =============================================================================
# 1. F1: Last Grand Prix Results + Full Driver Championship + Full 11 Constructors
# =============================================================================
def fetch_f1_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    now_year = now.year
    season_used = str(now_year)

    try:
        # Try current year first; if off-season (0 standings), fall back to previous completed season
        drv_json = _http_get_json(
            f"https://api.jolpi.ca/ergast/f1/{now_year}/driverStandings.json",
            proxy_url=proxy_url,
        )
        drv_lists = drv_json.get("MRData", {}).get("StandingsTable", {}).get("StandingsLists", [])
        if not drv_lists:
            season_used = str(now_year - 1)
            drv_json = _http_get_json(
                f"https://api.jolpi.ca/ergast/f1/{season_used}/driverStandings.json",
                proxy_url=proxy_url,
            )
            drv_lists = drv_json.get("MRData", {}).get("StandingsTable", {}).get("StandingsLists", [])

        # Fetch constructor standings & last race concurrently for the resolved season
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f_con = pool.submit(
                _http_get_json,
                f"https://api.jolpi.ca/ergast/f1/{season_used}/constructorStandings.json",
                proxy_url,
            )
            f_race = pool.submit(
                _http_get_json,
                f"https://api.jolpi.ca/ergast/f1/{season_used}/last/results.json",
                proxy_url,
            )
            con_json = f_con.result()
            race_json = f_race.result()

        # Parse Driver Standings
        driver_standings: List[Dict[str, Any]] = []
        if drv_lists:
            for row in drv_lists[0].get("DriverStandings", []):
                drv = row.get("Driver", {})
                cons = (row.get("Constructors") or [{}])[0]
                team_en = cons.get("name", "")
                team_cn, team_color = translate_f1_team(team_en)
                given = drv.get("givenName", "")
                family = drv.get("familyName", "")
                driver_standings.append(
                    {
                        "position": int(row.get("position") or 0),
                        "code": drv.get("code") or family[:3].upper(),
                        "number": drv.get("permanentNumber") or "",
                        "driver_cn": translate_f1_driver(given, family),
                        "driver_en": f"{given} {family}".strip(),
                        "team_cn": team_cn,
                        "team_en": team_en,
                        "team_color": team_color,
                        "points": float(row.get("points") or 0),
                        "wins": int(row.get("wins") or 0),
                    }
                )

        # Parse Constructor Standings
        constructor_standings: List[Dict[str, Any]] = []
        con_lists = con_json.get("MRData", {}).get("StandingsTable", {}).get("StandingsLists", [])
        if con_lists:
            for row in con_lists[0].get("ConstructorStandings", []):
                cons = row.get("Constructor", {})
                team_en = cons.get("name", "")
                team_cn, team_color = translate_f1_team(team_en)
                constructor_standings.append(
                    {
                        "position": int(row.get("position") or 0),
                        "team_cn": team_cn,
                        "team_en": team_en,
                        "team_color": team_color,
                        "points": float(row.get("points") or 0),
                        "wins": int(row.get("wins") or 0),
                    }
                )

        # Parse Last Grand Prix Results
        races = race_json.get("MRData", {}).get("RaceTable", {}).get("Races", [])
        last_race: Dict[str, Any] = {
            "season": season_used,
            "round": "",
            "race_cn": "",
            "race_en": "",
            "circuit": "",
            "date": "",
            "results": [],
        }
        if races:
            race = races[0]
            race_en = race.get("raceName", "")
            last_race["round"] = race.get("round", "")
            last_race["race_en"] = race_en
            last_race["race_cn"] = translate_f1_race(race_en)
            last_race["circuit"] = race.get("Circuit", {}).get("circuitName", "")
            last_race["date"] = race.get("date", "")
            for r in race.get("Results", []):
                drv = r.get("Driver", {})
                cons = r.get("Constructor", {})
                team_en = cons.get("name", "")
                team_cn, team_color = translate_f1_team(team_en)
                given = drv.get("givenName", "")
                family = drv.get("familyName", "")
                time_str = (r.get("Time") or {}).get("time") or r.get("status") or ""
                last_race["results"].append(
                    {
                        "position": int(r.get("position") or 0),
                        "code": drv.get("code") or family[:3].upper(),
                        "number": r.get("number") or drv.get("permanentNumber") or "",
                        "driver_cn": translate_f1_driver(given, family),
                        "driver_en": f"{given} {family}".strip(),
                        "team_cn": team_cn,
                        "team_en": team_en,
                        "team_color": team_color,
                        "time": time_str,
                        "points": float(r.get("points") or 0),
                        "grid": int(r.get("grid") or 0),
                    }
                )

        # Build concise Chinese broadcast summary lines
        broadcast_lines: List[str] = []
        if last_race["results"]:
            p = last_race["results"][:3]
            podium_txt = "、".join(
                f"第{idx}名{x['driver_cn']}（{x['team_cn']}）" for idx, x in enumerate(p, 1)
            )
            broadcast_lines.append(
                f"F1 {last_race['season']}赛季{last_race['race_cn']}完赛：前三名为{podium_txt}。"
            )
        if driver_standings:
            top3 = "、".join(
                f"{d['driver_cn']}（{int(d['points']) if d['points'].is_integer() else d['points']}分）"
                for d in driver_standings[:3]
            )
            broadcast_lines.append(f"F1 {season_used}赛季车手积分榜前三：{top3}。")
        if constructor_standings:
            top3c = "、".join(
                f"{c['team_cn']}（{int(c['points']) if c['points'].is_integer() else c['points']}分）"
                for c in constructor_standings[:3]
            )
            broadcast_lines.append(f"F1 {season_used}赛季车队积分榜前三：{top3c}。")

        elapsed = int((time.perf_counter() - t0) * 1000)
        latest_date = last_race.get("date") or ""
        active_this_week = _is_within_days(latest_date, days, now)
        status_note = (
            f"{season_used}赛季 · {last_race['race_cn']} · {len(driver_standings)}位车手/{len(constructor_standings)}车队"
            if active_this_week
            else f"本周休赛（最近一站 {latest_date or '-'}）· {len(driver_standings)}车手/{len(constructor_standings)}车队"
        )
        return (
            {
                "season": season_used,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "last_race": last_race,
                "driver_standings": driver_standings,
                "constructor_standings": constructor_standings,
                "broadcast_lines": broadcast_lines if active_this_week else [],
                "all_broadcast_lines": broadcast_lines,
            },
            {
                "sport": "F1",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "elapsed_ms": elapsed,
                "detail": status_note,
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {
                "season": season_used,
                "active_this_week": False,
                "latest_event_date": "",
                "last_race": {"results": []},
                "driver_standings": [],
                "constructor_standings": [],
                "broadcast_lines": [],
                "all_broadcast_lines": [],
            },
            {
                "sport": "F1",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


# =============================================================================
# 2. NBA: Past-7-Day Scoreboard + Top Single-Game Star Performers
# =============================================================================
def fetch_nba_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    date_strs = [(now - timedelta(days=i)).strftime("%Y%m%d") for i in range(max(1, min(days, 10)))]

    games: List[Dict[str, Any]] = []
    star_performances: List[Dict[str, Any]] = []

    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=7) as pool:
            futs = {
                pool.submit(
                    _http_get_json,
                    f"https://site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard?dates={ds}",
                    proxy_url,
                ): ds
                for ds in date_strs
            }
            for fut in concurrent.futures.as_completed(futs):
                ds = futs[fut]
                try:
                    data = fut.result()
                except Exception:
                    continue

                date_fmt = f"{ds[:4]}-{ds[4:6]}-{ds[6:]}"
                for ev in data.get("events", []):
                    comp = (ev.get("competitions") or [{}])[0]
                    status_type = comp.get("status", {}).get("type", {})
                    if not status_type.get("completed", False):
                        continue

                    competitors = comp.get("competitors", [])
                    if len(competitors) < 2:
                        continue

                    home = next((c for c in competitors if c.get("homeAway") == "home"), competitors[0])
                    away = next((c for c in competitors if c.get("homeAway") == "away"), competitors[1])

                    h_en = home.get("team", {}).get("displayName", "")
                    a_en = away.get("team", {}).get("displayName", "")
                    h_cn, h_color = translate_nba_team(h_en)
                    a_cn, a_color = translate_nba_team(a_en)
                    h_score = int(home.get("score") or 0)
                    a_score = int(away.get("score") or 0)

                    # Extract top leaders for both teams
                    game_mvp = None
                    best_pts = -1
                    for side, team_cn, team_color, opp_cn in (
                        (home, h_cn, h_color, a_cn),
                        (away, a_cn, a_color, h_cn),
                    ):
                        side_stats: Dict[str, Tuple[str, str]] = {}
                        for ldr in side.get("leaders", []):
                            cat = (ldr.get("shortDisplayName") or ldr.get("name") or "").lower()
                            top = (ldr.get("leaders") or [None])[0]
                            if not top:
                                continue
                            ath = top.get("athlete", {})
                            pname = ath.get("displayName") or ath.get("shortName") or ""
                            val = str(top.get("displayValue") or "")
                            if not pname:
                                continue
                            if "pts" in cat or "point" in cat:
                                side_stats["pts"] = (pname, val)
                            elif "reb" in cat:
                                side_stats["reb"] = (pname, val)
                            elif "ast" in cat or "assist" in cat:
                                side_stats["ast"] = (pname, val)

                        if "pts" in side_stats:
                            p_name, p_pts_str = side_stats["pts"]
                            try:
                                p_pts = float(p_pts_str)
                            except ValueError:
                                p_pts = 0.0
                            reb_str = side_stats["reb"][1] if side_stats.get("reb", ("", ""))[0] == p_name else ""
                            ast_str = side_stats["ast"][1] if side_stats.get("ast", ("", ""))[0] == p_name else ""
                            perf = {
                                "player": p_name,
                                "team_cn": team_cn,
                                "team_color": team_color,
                                "opponent_cn": opp_cn,
                                "points": int(p_pts),
                                "rebounds": reb_str,
                                "assists": ast_str,
                                "date": date_fmt,
                                "match_score": f"{a_cn} {a_score}-{h_score} {h_cn}",
                            }
                            star_performances.append(perf)
                            if p_pts > best_pts:
                                best_pts = p_pts
                                game_mvp = perf

                    games.append(
                        {
                            "id": str(ev.get("id") or f"{ds}-{a_en}-{h_en}"),
                            "date": date_fmt,
                            "away_cn": a_cn,
                            "away_en": a_en,
                            "away_color": a_color,
                            "away_score": a_score,
                            "home_cn": h_cn,
                            "home_en": h_en,
                            "home_color": h_color,
                            "home_score": h_score,
                            "winner": "home" if h_score >= a_score else "away",
                            "mvp": game_mvp,
                        }
                    )

        games.sort(key=lambda g: (g["date"], g["home_score"] + g["away_score"]), reverse=True)
        # Keep highest-scoring performance per player in the window
        star_performances.sort(key=lambda x: (x["points"], x["date"]), reverse=True)
        seen_players = set()
        top_players: List[Dict[str, Any]] = []
        for sp in star_performances:
            if sp["player"] in seen_players:
                continue
            seen_players.add(sp["player"])
            top_players.append(sp)

        broadcast_lines: List[str] = []
        for g in games[:5]:
            mvp_txt = f"，{g['mvp']['player']}砍下{g['mvp']['points']}分" if g.get("mvp") else ""
            if g["home_score"] >= g["away_score"]:
                broadcast_lines.append(
                    f"NBA常规赛（{g['date'][5:]}）：{g['home_cn']} {g['home_score']}-{g['away_score']} 力克{g['away_cn']}{mvp_txt}。"
                )
            else:
                broadcast_lines.append(
                    f"NBA常规赛（{g['date'][5:]}）：{g['away_cn']}客场 {g['away_score']}-{g['home_score']} 击败{g['home_cn']}{mvp_txt}。"
                )

        elapsed = int((time.perf_counter() - t0) * 1000)
        latest_date = games[0]["date"] if games else ""
        active_this_week = bool(games)
        return (
            {
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "games": games[:24],
                "top_players": top_players[:20],
                "broadcast_lines": broadcast_lines,
            },
            {
                "sport": "NBA",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "elapsed_ms": elapsed,
                "detail": f"近{days}天 {len(games)}场赛果 · {len(top_players)}位焦点球员",
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {"active_this_week": False, "latest_event_date": "", "games": [], "top_players": [], "broadcast_lines": []},
            {
                "sport": "NBA",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


# =============================================================================
# 3. UEFA Champions League: Latest Matchday Results + Goal Scorers
# =============================================================================
def fetch_ucl_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)

    # UCL games are played on Tue/Wed (weekday 1, 2), Thu (3), and Sat Final (5); scan last 42 days
    candidate_dates: List[str] = []
    for i in range(42):
        dt = now - timedelta(days=i)
        if dt.weekday() in (1, 2, 3, 5):
            candidate_dates.append(dt.strftime("%Y%m%d"))

    matches: List[Dict[str, Any]] = []
    latest_matchday = ""

    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            futs = {
                pool.submit(
                    _http_get_json,
                    f"https://site.api.espn.com/apis/site/v2/sports/soccer/uefa.champions/scoreboard?dates={ds}",
                    proxy_url,
                ): ds
                for ds in candidate_dates[:16]
            }
            by_date: Dict[str, List[Dict[str, Any]]] = {}
            for fut in concurrent.futures.as_completed(futs):
                ds = futs[fut]
                try:
                    data = fut.result()
                except Exception:
                    continue
                evs = data.get("events", [])
                if not evs:
                    continue
                date_fmt = f"{ds[:4]}-{ds[4:6]}-{ds[6:]}"
                day_matches: List[Dict[str, Any]] = []
                for ev in evs:
                    comp = (ev.get("competitions") or [{}])[0]
                    status_type = comp.get("status", {}).get("type", {})
                    if not status_type.get("completed", False):
                        continue
                    competitors = comp.get("competitors", [])
                    if len(competitors) < 2:
                        continue
                    home = next((c for c in competitors if c.get("homeAway") == "home"), competitors[0])
                    away = next((c for c in competitors if c.get("homeAway") == "away"), competitors[1])
                    h_en = home.get("team", {}).get("displayName", "")
                    a_en = away.get("team", {}).get("displayName", "")
                    h_cn, h_color = translate_ucl_club(h_en)
                    a_cn, a_color = translate_ucl_club(a_en)
                    h_score = int(home.get("score") or 0)
                    a_score = int(away.get("score") or 0)

                    scorers: List[str] = []
                    for d in comp.get("details", []):
                        if not d.get("scoringPlay"):
                            continue
                        clk = (d.get("clock") or {}).get("displayValue", "")
                        aths = d.get("athletesInvolved") or []
                        pname = aths[0].get("athlete", {}).get("displayName", "") if aths else ""
                        if pname:
                            scorers.append(f"{pname} {clk}".strip())

                    day_matches.append(
                        {
                            "id": str(ev.get("id") or f"{ds}-{h_en}-{a_en}"),
                            "date": date_fmt,
                            "home_cn": h_cn,
                            "home_en": h_en,
                            "home_color": h_color,
                            "home_score": h_score,
                            "away_cn": a_cn,
                            "away_en": a_en,
                            "away_color": a_color,
                            "away_score": a_score,
                            "scorers": scorers[:4],
                        }
                    )
                if day_matches:
                    by_date[date_fmt] = day_matches

        # Take the most recent 2 matchdays (a complete Tue+Wed UCL round)
        sorted_dates = sorted(by_date.keys(), reverse=True)
        if sorted_dates:
            latest_matchday = sorted_dates[0]
            for d in sorted_dates[:2]:
                matches.extend(by_date[d])

        # Prioritize matches with goals and famous clubs
        matches.sort(key=lambda m: (m["date"], m["home_score"] + m["away_score"]), reverse=True)

        broadcast_lines: List[str] = []
        for m in matches[:5]:
            scorer_txt = f"（进球：{'、'.join(m['scorers'][:2])}）" if m["scorers"] else ""
            broadcast_lines.append(
                f"欧冠（{m['date'][5:]}）：{m['home_cn']} {m['home_score']}-{m['away_score']} {m['away_cn']}{scorer_txt}。"
            )

        elapsed = int((time.perf_counter() - t0) * 1000)
        active_this_week = _is_within_days(latest_matchday, days, now)
        detail = (
            f"近{days}天比赛日 {latest_matchday} · {len(matches)}场赛果"
            if active_this_week
            else f"本周无赛（最近比赛日 {latest_matchday or '-'}）"
        )
        return (
            {
                "active_this_week": active_this_week,
                "latest_event_date": latest_matchday,
                "latest_matchday": latest_matchday,
                "matches": matches[:18],
                "broadcast_lines": broadcast_lines if active_this_week else [],
            },
            {
                "sport": "欧冠",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": latest_matchday,
                "elapsed_ms": elapsed,
                "detail": detail,
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {"active_this_week": False, "latest_event_date": "", "latest_matchday": "", "matches": [], "broadcast_lines": []},
            {
                "sport": "欧冠",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


# =============================================================================
# 4. League of Legends Esports: Recent Match Results + LPL/LCK Top Team Rosters
# =============================================================================
def fetch_lol_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    hdrs = {"x-api-key": LOL_API_KEY}

    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f_sched = pool.submit(
                _http_get_json,
                "https://esports-api.lolesports.com/persisted/gw/getSchedule?hl=zh-CN",
                proxy_url,
                hdrs,
            )
            f_teams = pool.submit(
                _http_get_json,
                "https://esports-api.lolesports.com/persisted/gw/getTeams?hl=zh-CN",
                proxy_url,
                hdrs,
            )
            sched_json = f_sched.result()
            teams_json = f_teams.result()

        # Recent completed matches
        raw_events = sched_json.get("data", {}).get("schedule", {}).get("events", [])
        matches: List[Dict[str, Any]] = []
        for ev in raw_events:
            if ev.get("state") != "completed":
                continue
            m = ev.get("match") or {}
            tms = m.get("teams") or []
            if len(tms) < 2:
                continue
            t1, t2 = tms[0], tms[1]
            c1 = t1.get("code") or t1.get("name", "")[:4]
            c2 = t2.get("code") or t2.get("name", "")[:4]
            w1 = int((t1.get("result") or {}).get("gameWins") or 0)
            w2 = int((t2.get("result") or {}).get("gameWins") or 0)
            league_name = (ev.get("league") or {}).get("name") or "LoL"
            start_iso = ev.get("startTime") or ""
            date_str = start_iso[:10] if len(start_iso) >= 10 else ""
            matches.append(
                {
                    "date": date_str,
                    "league": league_name,
                    "team1_name": t1.get("name") or c1,
                    "team1_code": c1,
                    "team1_color": LOL_TEAM_COLORS.get(c1, "#38BDF8"),
                    "team1_score": w1,
                    "team2_name": t2.get("name") or c2,
                    "team2_code": c2,
                    "team2_color": LOL_TEAM_COLORS.get(c2, "#F59E0B"),
                    "team2_score": w2,
                    "winner": "team1" if w1 >= w2 else "team2",
                }
            )
        matches.sort(key=lambda x: x["date"], reverse=True)

        # Top LPL & LCK rosters
        role_order = {"top": 0, "jungle": 1, "mid": 2, "bottom": 3, "support": 4}
        priority_codes = ["BLG", "TES", "AL", "JDG", "WBG", "IG", "T1", "GEN", "HLE", "DK", "KT", "LNG"]
        rosters: List[Dict[str, Any]] = []
        for t in teams_json.get("data", {}).get("teams", []):
            league = (t.get("homeLeague") or {}).get("name") or ""
            players = t.get("players") or []
            if league not in ("LPL", "LCK") or len(players) < 5:
                continue
            code = t.get("code") or ""
            # Pick one primary player per role in standard Top/Jungle/Mid/Bot/Sup order
            sorted_p = sorted(players, key=lambda p: role_order.get((p.get("role") or "").lower(), 9))
            seen_roles = set()
            lineup: List[Dict[str, str]] = []
            for p in sorted_p:
                r_key = (p.get("role") or "").lower()
                if r_key in role_order and r_key not in seen_roles:
                    seen_roles.add(r_key)
                    lineup.append(
                        {
                            "role_cn": translate_lol_role(r_key),
                            "role_en": r_key,
                            "id": p.get("summonerName") or "",
                        }
                    )
            if len(lineup) < 5:
                continue
            pri = priority_codes.index(code) if code in priority_codes else 99
            rosters.append(
                {
                    "priority": pri,
                    "league": league,
                    "code": code,
                    "name": t.get("name") or code,
                    "color": LOL_TEAM_COLORS.get(code, "#C89B3C" if league == "LCK" else "#E11D48"),
                    "players": lineup,
                }
            )
        rosters.sort(key=lambda x: (x["priority"], x["league"], x["name"]))

        elapsed = int((time.perf_counter() - t0) * 1000)
        latest_date = matches[0]["date"] if matches else ""
        week_matches = [m for m in matches if _is_within_days(m["date"], days, now)]
        active_this_week = bool(week_matches)
        broadcast_lines: List[str] = []
        for m in (week_matches if active_this_week else matches)[:4]:
            if m["team1_score"] >= m["team2_score"]:
                broadcast_lines.append(
                    f"英雄联盟 {m['league']}（{m['date'][5:]}）：{m['team1_code']} {m['team1_score']}-{m['team2_score']} 战胜 {m['team2_code']}。"
                )
            else:
                broadcast_lines.append(
                    f"英雄联盟 {m['league']}（{m['date'][5:]}）：{m['team2_code']} {m['team2_score']}-{m['team1_score']} 战胜 {m['team1_code']}。"
                )
        detail = (
            f"近{days}天 {len(week_matches)}场赛果 · {len(rosters)}支LPL/LCK战队"
            if active_this_week
            else f"本周休赛（最近比赛 {latest_date or '-'}）· {len(rosters)}支战队"
        )
        return (
            {
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "matches": (week_matches if active_this_week else matches)[:20],
                "rosters": rosters[:16],
                "broadcast_lines": broadcast_lines if active_this_week else [],
            },
            {
                "sport": "英雄联盟",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "elapsed_ms": elapsed,
                "detail": detail,
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {"active_this_week": False, "latest_event_date": "", "matches": [], "rosters": [], "broadcast_lines": []},
            {
                "sport": "英雄联盟",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


# =============================================================================
# 5. Premier League (英超): Live Standings + Past N Days Results & Scorers
# =============================================================================
def fetch_epl_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    date_strs = [(now - timedelta(days=i)).strftime("%Y%m%d") for i in range(max(1, min(days, 14)))]

    try:
        standings: List[Dict[str, Any]] = []
        matches: List[Dict[str, Any]] = []
        season_name = ""

        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            f_st = pool.submit(
                _http_get_json,
                "https://site.api.espn.com/apis/v2/sports/soccer/eng.1/standings",
                proxy_url,
            )
            f_days = {
                pool.submit(
                    _http_get_json,
                    f"https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/scoreboard?dates={ds}",
                    proxy_url,
                ): ds
                for ds in date_strs
            }

            st_json = f_st.result()
            children = st_json.get("children") or []
            if children:
                season_name = children[0].get("name") or "Premier League"
                for entry in children[0].get("standings", {}).get("entries", []):
                    t_en = entry.get("team", {}).get("displayName", "")
                    t_cn, t_color = translate_ucl_club(t_en)
                    smap = {s.get("name"): s.get("displayValue") for s in entry.get("stats", [])}
                    standings.append(
                        {
                            "position": int(smap.get("rank") or 0),
                            "team_cn": t_cn,
                            "team_en": t_en,
                            "team_color": t_color,
                            "played": smap.get("gamesPlayed", "0"),
                            "record": smap.get("overall", ""),
                            "gd": smap.get("pointDifferential", "0"),
                            "points": int(float(smap.get("points") or 0)),
                        }
                    )
                standings.sort(key=lambda x: x["position"])

            seen_match_ids = set()
            for fut, ds in f_days.items():
                try:
                    data = fut.result()
                except Exception:
                    continue
                date_fmt = f"{ds[:4]}-{ds[4:6]}-{ds[6:]}"
                for ev in data.get("events", []):
                    ev_id = str(ev.get("id") or "")
                    if ev_id in seen_match_ids:
                        continue
                    comp = (ev.get("competitions") or [{}])[0]
                    if not comp.get("status", {}).get("type", {}).get("completed", False):
                        continue
                    competitors = comp.get("competitors", [])
                    if len(competitors) < 2:
                        continue
                    seen_match_ids.add(ev_id)
                    home = next((c for c in competitors if c.get("homeAway") == "home"), competitors[0])
                    away = next((c for c in competitors if c.get("homeAway") == "away"), competitors[1])
                    h_en = home.get("team", {}).get("displayName", "")
                    a_en = away.get("team", {}).get("displayName", "")
                    h_cn, h_color = translate_ucl_club(h_en)
                    a_cn, a_color = translate_ucl_club(a_en)
                    h_score = int(home.get("score") or 0)
                    a_score = int(away.get("score") or 0)
                    scorers: List[str] = []
                    for d in comp.get("details", []):
                        if not d.get("scoringPlay"):
                            continue
                        clk = (d.get("clock") or {}).get("displayValue", "")
                        aths = d.get("athletesInvolved") or []
                        pname = aths[0].get("athlete", {}).get("displayName", "") if aths else ""
                        if pname:
                            scorers.append(f"{pname} {clk}".strip())
                    matches.append(
                        {
                            "id": ev_id,
                            "date": date_fmt,
                            "home_cn": h_cn,
                            "home_color": h_color,
                            "home_score": h_score,
                            "away_cn": a_cn,
                            "away_color": a_color,
                            "away_score": a_score,
                            "scorers": scorers[:4],
                        }
                    )

        matches.sort(key=lambda m: (m["date"], m["home_score"] + m["away_score"]), reverse=True)
        broadcast_lines: List[str] = []
        if standings:
            top3 = "、".join(f"{x['team_cn']}（{x['points']}分）" for x in standings[:3])
            broadcast_lines.append(f"英超积分榜前三：{top3}。")
        for m in matches[:4]:
            sc_txt = f"（进球：{'、'.join(m['scorers'][:2])}）" if m["scorers"] else ""
            broadcast_lines.append(
                f"英超（{m['date'][5:]}）：{m['home_cn']} {m['home_score']}-{m['away_score']} {m['away_cn']}{sc_txt}。"
            )

        elapsed = int((time.perf_counter() - t0) * 1000)
        latest_date = matches[0]["date"] if matches else ""
        active_this_week = bool(matches)
        return (
            {
                "season": season_name,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "standings": standings[:20],
                "matches": matches[:16],
                "broadcast_lines": broadcast_lines if active_this_week else [],
            },
            {
                "sport": "英超",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": latest_date,
                "elapsed_ms": elapsed,
                "detail": f"近{days}天 {len(matches)}场赛果 · {len(standings)}队积分榜",
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {"season": "", "active_this_week": False, "latest_event_date": "", "standings": [], "matches": [], "broadcast_lines": []},
            {
                "sport": "英超",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


def _vlr_eta_within_days(eta: str, days: int) -> bool:
    s = (eta or "").lower().strip()
    if not s or "mo" in s or "y" in s:
        return False
    if not re.search(r"\d+\s*(?:w|d|h|m|s)", s):
        return False
    m_w = re.search(r"(\d+)\s*w", s)
    m_d = re.search(r"(\d+)\s*d", s)
    total_days = (int(m_w.group(1)) * 7 if m_w else 0) + (int(m_d.group(1)) if m_d else 0)
    return total_days <= days


# =============================================================================
# 6. VALORANT / VCT (无畏契约): VCT CN Team Rankings + Global Recent Results
# =============================================================================
def fetch_valorant_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f_rank = pool.submit(_http_get_text, "https://www.vlr.gg/rankings/china", proxy_url)
            f_res = pool.submit(_http_get_text, "https://www.vlr.gg/matches/results", proxy_url)
            rank_html = f_rank.result()
            res_html = f_res.result()

        # Parse VCT China rankings from vlr.gg
        rankings: List[Dict[str, Any]] = []
        rank_blocks = re.findall(
            r'<div class="rank-item wf-card fc-flex">([\s\S]*?)</div>\s*</a>\s*</div>|<div class="rank-item wf-card fc-flex">([\s\S]*?)(?=<div class="rank-item wf-card|$)',
            rank_html,
        )
        for pair in rank_blocks:
            blk = pair[0] or pair[1]
            m_pos = re.search(r'class="rank-item-rank-num"[^>]*>\s*(\d+)\s*<', blk)
            m_team = re.search(r'<img[^>]+alt="([^"]+)"', blk)
            m_rating = re.search(r'class="rank-item-rating"[^>]*>\s*(\d+)\s*<', blk)
            if not (m_pos and m_team and m_rating):
                continue
            t_en = html.unescape(m_team.group(1)).strip()
            t_cn, t_color = translate_vct_team(t_en)
            rankings.append(
                {
                    "position": int(m_pos.group(1)),
                    "team_cn": t_cn,
                    "team_en": t_en,
                    "team_color": t_color,
                    "rating": int(m_rating.group(1)),
                }
            )
            if len(rankings) >= 15:
                break

        # Parse recent global match results from vlr.gg
        matches: List[Dict[str, Any]] = []
        match_blocks = re.findall(
            r'<a href="/\d+/[^"]+" class="wf-module-item match-item[\s\S]*?</a>',
            res_html,
        )
        for blk in match_blocks[:24]:
            t_names = [
                re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", "", x))).strip()
                for x in re.findall(r'class="text-of"[^>]*>([\s\S]*?)</div>', blk)
            ]
            t_scores = [
                x.strip()
                for x in re.findall(r'class="match-item-vs-team-score[^"]*"[^>]*>([\s\S]*?)</div>', blk)
            ]
            ev_raw = re.findall(r'class="match-item-event[^"]*"[^>]*>([\s\S]*?)</div>', blk)
            event_name = (
                re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", " ", ev_raw[0]))).strip()
                if ev_raw
                else "VCT"
            )
            if len(t_names) < 2 or len(t_scores) < 2:
                continue
            try:
                s1, s2 = int(t_scores[0]), int(t_scores[1])
            except ValueError:
                continue
            n1_cn, c1 = translate_vct_team(t_names[0])
            n2_cn, c2 = translate_vct_team(t_names[1])
            m_eta = re.search(r'class="ml-eta[^"]*"[^>]*>([\s\S]*?)</div>', blk)
            eta_str = re.sub(r"\s+", " ", html.unescape(m_eta.group(1))).strip() if m_eta else ""
            in_week = _vlr_eta_within_days(eta_str, days)
            matches.append(
                {
                    "event": event_name[:38],
                    "eta": eta_str,
                    "within_week": in_week,
                    "team1_name": n1_cn,
                    "team1_color": c1,
                    "team1_score": s1,
                    "team2_name": n2_cn,
                    "team2_color": c2,
                    "team2_score": s2,
                    "winner": "team1" if s1 >= s2 else "team2",
                }
            )
            if len(matches) >= 16:
                break

        week_matches = [m for m in matches if m.get("within_week")]
        active_this_week = bool(week_matches)
        broadcast_lines: List[str] = []
        if rankings and active_this_week:
            top3 = "、".join(f"{r['team_cn']}（{r['rating']}分）" for r in rankings[:3])
            broadcast_lines.append(f"无畏契约 CN 赛区战队实力榜前三：{top3}。")
        for m in (week_matches or matches)[:3]:
            if m["team1_score"] >= m["team2_score"]:
                broadcast_lines.append(
                    f"无畏契约（{m['event']}）：{m['team1_name']} {m['team1_score']}-{m['team2_score']} 战胜 {m['team2_name']}。"
                )
            else:
                broadcast_lines.append(
                    f"无畏契约（{m['event']}）：{m['team2_name']} {m['team2_score']}-{m['team1_score']} 战胜 {m['team1_name']}。"
                )

        elapsed = int((time.perf_counter() - t0) * 1000)
        detail = (
            f"近{days}天 {len(week_matches)}场赛果 · CN赛区 {len(rankings)}支战队"
            if active_this_week
            else f"本周无大赛（CN赛区 {len(rankings)}支战队榜）"
        )
        return (
            {
                "active_this_week": active_this_week,
                "latest_event_date": week_matches[0]["eta"] if week_matches else (matches[0]["eta"] if matches else ""),
                "rankings": rankings,
                "matches": week_matches if active_this_week else matches,
                "broadcast_lines": broadcast_lines if active_this_week else [],
            },
            {
                "sport": "无畏契约",
                "ok": True,
                "active_this_week": active_this_week,
                "latest_event_date": week_matches[0]["eta"] if week_matches else "",
                "elapsed_ms": elapsed,
                "detail": detail,
                "error": "",
            },
        )
    except Exception as exc:
        elapsed = int((time.perf_counter() - t0) * 1000)
        return (
            {"active_this_week": False, "latest_event_date": "", "rankings": [], "matches": [], "broadcast_lines": []},
            {
                "sport": "无畏契约",
                "ok": False,
                "active_this_week": False,
                "latest_event_date": "",
                "elapsed_ms": elapsed,
                "detail": "",
                "error": f"{type(exc).__name__}: {exc}",
            },
        )


# =============================================================================
# 7. Reserved Major Events: Olympics (Summer & Winter) & FIFA World Cup
# =============================================================================
def fetch_olympics_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    # Upcoming major Olympic Games (Summer & Winter)
    upcoming_games = [
        ("2028 洛杉矶夏季奥运会", "2028-07-14", "2028-07-30", "夏奥会", "美国·洛杉矶"),
        ("2030 法国阿尔卑斯冬奥会", "2030-02-01", "2030-02-17", "冬奥会", "法国·阿尔卑斯"),
        ("2032 布里斯班夏季奥运会", "2032-07-23", "2032-08-08", "夏奥会", "澳大利亚·布里斯班"),
    ]
    next_event = upcoming_games[0]
    active_this_week = False
    days_until = 0
    for name, start_s, end_s, kind, host in upcoming_games:
        s_dt = datetime.strptime(start_s, "%Y-%m-%d").replace(tzinfo=LOCAL_TZ)
        e_dt = datetime.strptime(end_s, "%Y-%m-%d").replace(tzinfo=LOCAL_TZ)
        if s_dt.date() - timedelta(days=2) <= now.date() <= e_dt.date() + timedelta(days=days):
            next_event = (name, start_s, end_s, kind, host)
            active_this_week = True
            days_until = max(0, (s_dt.date() - now.date()).days)
            break
        if s_dt.date() > now.date():
            next_event = (name, start_s, end_s, kind, host)
            days_until = (s_dt.date() - now.date()).days
            break

    elapsed = int((time.perf_counter() - t0) * 1000)
    return (
        {
            "reserved": True,
            "active_this_week": active_this_week,
            "next_event": {
                "name": next_event[0],
                "start_date": next_event[1],
                "end_date": next_event[2],
                "kind": next_event[3],
                "host": next_event[4],
                "days_until": days_until,
            },
            "upcoming_list": [
                {"name": n, "start_date": s, "kind": k, "host": h}
                for n, s, _, k, h in upcoming_games
            ],
            "medals": [],
            "broadcast_lines": [],
        },
        {
            "sport": "奥运会/冬奥",
            "ok": True,
            "active_this_week": active_this_week,
            "reserved": True,
            "elapsed_ms": elapsed,
            "detail": f"专题预留 · 距{next_event[0]}还有 {days_until} 天",
            "error": "",
        },
    )


def fetch_worldcup_data(days: int = 7, proxy_url: str = "") -> Tuple[Dict[str, Any], Dict[str, Any]]:
    t0 = time.perf_counter()
    now = datetime.now(tz=LOCAL_TZ)
    matches: List[Dict[str, Any]] = []

    # Check ESPN FIFA World Cup scoreboard for past N days (auto-activates during tournament!)
    try:
        date_strs = [(now - timedelta(days=i)).strftime("%Y%m%d") for i in range(max(1, min(days, 7)))]
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            futs = {
                pool.submit(
                    _http_get_json,
                    f"https://site.api.espn.com/apis/site/v2/sports/soccer/fifa.world/scoreboard?dates={ds}",
                    proxy_url,
                ): ds
                for ds in date_strs
            }
            for fut, ds in futs.items():
                try:
                    data = fut.result()
                except Exception:
                    continue
                date_fmt = f"{ds[:4]}-{ds[4:6]}-{ds[6:]}"
                for ev in data.get("events", []):
                    comp = (ev.get("competitions") or [{}])[0]
                    if not comp.get("status", {}).get("type", {}).get("completed", False):
                        continue
                    competitors = comp.get("competitors", [])
                    if len(competitors) < 2:
                        continue
                    home = next((c for c in competitors if c.get("homeAway") == "home"), competitors[0])
                    away = next((c for c in competitors if c.get("homeAway") == "away"), competitors[1])
                    h_cn, h_color = translate_ucl_club(home.get("team", {}).get("displayName", ""))
                    a_cn, a_color = translate_ucl_club(away.get("team", {}).get("displayName", ""))
                    scorers = []
                    for d in comp.get("details", []):
                        if not d.get("scoringPlay"):
                            continue
                        clk = (d.get("clock") or {}).get("displayValue", "")
                        aths = d.get("athletesInvolved") or []
                        pname = aths[0].get("athlete", {}).get("displayName", "") if aths else ""
                        if pname:
                            scorers.append(f"{pname} {clk}".strip())
                    matches.append(
                        {
                            "date": date_fmt,
                            "home_cn": h_cn,
                            "home_color": h_color,
                            "home_score": int(home.get("score") or 0),
                            "away_cn": a_cn,
                            "away_color": a_color,
                            "away_score": int(away.get("score") or 0),
                            "scorers": scorers[:4],
                        }
                    )
    except Exception:
        pass

    matches.sort(key=lambda m: m["date"], reverse=True)
    active_this_week = bool(matches)
    next_wc_date = datetime(2030, 6, 8, tzinfo=LOCAL_TZ)
    days_until = max(0, (next_wc_date.date() - now.date()).days)

    broadcast_lines = [
        f"世界杯（{m['date'][5:]}）：{m['home_cn']} {m['home_score']}-{m['away_score']} {m['away_cn']}。"
        for m in matches[:4]
    ]
    elapsed = int((time.perf_counter() - t0) * 1000)
    return (
        {
            "reserved": True,
            "active_this_week": active_this_week,
            "next_event": {
                "name": "2030 国际足联世界杯",
                "start_date": "2030-06-08",
                "host": "西班牙 / 葡萄牙 / 摩洛哥（百年纪念赛）",
                "days_until": days_until,
            },
            "matches": matches[:12],
            "broadcast_lines": broadcast_lines,
        },
        {
            "sport": "世界杯",
            "ok": True,
            "active_this_week": active_this_week,
            "reserved": True,
            "elapsed_ms": elapsed,
            "detail": (
                f"近{days}天 {len(matches)}场赛果"
                if active_this_week
                else f"专题预留 · 距2030世界杯还有 {days_until} 天"
            ),
            "error": "",
        },
    )


def fetch_all_sports(
    days: int = 7, proxy_url: str = ""
) -> Dict[str, Any]:
    """Fetch F1, NBA, UCL, EPL, LoL, VALORANT + reserved Olympics & World Cup slots."""
    now = datetime.now(tz=LOCAL_TZ)
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        f_f1 = pool.submit(fetch_f1_data, days, proxy_url)
        f_nba = pool.submit(fetch_nba_data, days, proxy_url)
        f_ucl = pool.submit(fetch_ucl_data, days, proxy_url)
        f_epl = pool.submit(fetch_epl_data, days, proxy_url)
        f_lol = pool.submit(fetch_lol_data, days, proxy_url)
        f_val = pool.submit(fetch_valorant_data, days, proxy_url)
        f_oly = pool.submit(fetch_olympics_data, days, proxy_url)
        f_wc = pool.submit(fetch_worldcup_data, days, proxy_url)

        f1_data, f1_st = f_f1.result()
        nba_data, nba_st = f_nba.result()
        ucl_data, ucl_st = f_ucl.result()
        epl_data, epl_st = f_epl.result()
        lol_data, lol_st = f_lol.result()
        val_data, val_st = f_val.result()
        oly_data, oly_st = f_oly.result()
        wc_data, wc_st = f_wc.result()

    all_broadcast_lines = (
        f1_data.get("broadcast_lines", [])
        + nba_data.get("broadcast_lines", [])
        + ucl_data.get("broadcast_lines", [])
        + epl_data.get("broadcast_lines", [])
        + lol_data.get("broadcast_lines", [])
        + val_data.get("broadcast_lines", [])
        + wc_data.get("broadcast_lines", [])
    )

    return {
        "generated_at": now.strftime("%Y-%m-%d %H:%M:%S"),
        "days": days,
        "statuses": [f1_st, nba_st, ucl_st, epl_st, lol_st, val_st, oly_st, wc_st],
        "f1": f1_data,
        "nba": nba_data,
        "ucl": ucl_data,
        "epl": epl_data,
        "lol": lol_data,
        "val": val_data,
        "olympics": oly_data,
        "worldcup": wc_data,
        "broadcast_lines": all_broadcast_lines,
    }
