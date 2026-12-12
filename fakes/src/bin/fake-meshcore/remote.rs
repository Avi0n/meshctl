// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The console of a repeater, a room or a sensor, to its admin over the
//! mesh: its settings kept and changed for real, read back as its firmware
//! says them (`CommonCLI`, `CommonRadioPrefs`), errors and all; and the
//! prefix a command comes with said back before its answer, as a companion
//! sends one to tell the answers apart.

use crate::radio::Contact;

/// What a node's console says to a command, prefix and all; none for one
/// it says nothing to, as a reboot.
pub fn answer(node: &mut Contact, neighbours: &str, clock: u32, command: &str) -> Option<String> {
    let command = command.trim_start();
    let (prefix, command) = if command.len() > 4 && command.as_bytes().get(2) == Some(&b'|') {
        command.split_at(3)
    } else {
        ("", command)
    };
    said(node, neighbours, clock, command).map(|said| format!("{prefix}{said}"))
}

/// Its settings as a factory repeater has them, by the name its console
/// reads each by; its name, where it is and its passwords are its own.
fn defaults(node: &Contact) -> Vec<(&'static str, String)> {
    let repeats = matches!(node.kind, 2 | 3);
    vec![
        ("owner.info", String::new()),
        ("advert.loc", "prefs".to_owned()),
        ("advert.interval", "2".to_owned()),
        ("flood.advert.interval", "47".to_owned()),
        ("radio", "869.618,62.5,8,8".to_owned()),
        ("tx", "22".to_owned()),
        ("af", "1.0".to_owned()),
        ("rxdelay", "0.0".to_owned()),
        ("txdelay", "0.5".to_owned()),
        ("direct.txdelay", "0.3".to_owned()),
        ("int.thresh", "0".to_owned()),
        ("agc.reset.interval", "0".to_owned()),
        ("multi.acks", "0".to_owned()),
        ("path.hash.mode", "0".to_owned()),
        ("cad", "off".to_owned()),
        ("radio.rxgain", "off".to_owned()),
        ("repeat", if repeats { "on" } else { "off" }.to_owned()),
        ("flood.max", "64".to_owned()),
        ("flood.max.advert", "8".to_owned()),
        ("flood.max.unscoped", "64".to_owned()),
        ("loop.detect", "minimal".to_owned()),
        ("allow.read.only", "off".to_owned()),
        ("powersaving", "off".to_owned()),
    ]
}

fn role(node: &Contact) -> &'static str {
    match node.kind {
        3 => "room_server",
        4 => "sensor",
        _ => "repeater",
    }
}

/// Sets a node's clock to `to`, as the firmware does only forward: how far
/// behind the radio's it is, none if ahead, as it cannot be kept ahead.
fn set_clock(node: &mut Contact, clock: u32, to: u32, refused: &str) -> String {
    if to > clock.saturating_sub(node.ways.behind) {
        node.ways.behind = clock.saturating_sub(to);
        format!("OK - clock set: {}", utc(to))
    } else {
        refused.to_owned()
    }
}

/// A time as the firmware's console writes it: `HH:MM - D/M/YYYY UTC`.
fn utc(at: u32) -> String {
    let days = i64::from(at / 86_400);
    // Days since 1970 to a date, by the proleptic Gregorian calendar.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{:02}:{:02} - {day}/{month}/{year} UTC",
        at / 3600 % 24,
        at / 60 % 60
    )
}

/// Its GPS, as the firmware's console has it: on a board without one, an
/// error, but for how often it would look.
fn gps(node: &mut Contact, rest: &str) -> String {
    const NONE: &str = "Error, gps provider not found";
    let period = node.ways.board.as_ref().map_or(0, |b| b.gps_period);
    let (word, given) = rest.split_once(' ').unwrap_or((rest, ""));
    match (word, node.ways.board.as_mut()) {
        ("period", _) if given.is_empty() => match period {
            0 => "> 0 (continuous)".to_owned(),
            p => format!("> {p}"),
        },
        ("period", board) => match (duration(given), board) {
            (None, _) => "Error, invalid gps period".to_owned(),
            (Some(_), None) => NONE.to_owned(),
            (Some(seconds), Some(board)) => {
                board.gps_period = seconds;
                board.gps_on = true;
                "OK".to_owned()
            }
        },
        ("on" | "off", None) => "Error, gps toggle not found".to_owned(),
        ("on" | "off", Some(board)) => {
            board.gps_on = word == "on";
            "OK".to_owned()
        }
        (_, None) => NONE.to_owned(),
        ("", Some(board)) => {
            let mode = match period {
                0 => "continuous".to_owned(),
                p => format!("periodic ({p}s)"),
            };
            if board.gps_on {
                let activity = if period > 0 { "waiting" } else { "active" };
                format!("> on, {activity}, no fix, {mode}")
            } else {
                format!("> off, {mode}")
            }
        }
        ("firstfix", Some(board)) if given.is_empty() => match board.first_fix {
            0 => "> 0 (no limit)".to_owned(),
            f => format!("> {f}"),
        },
        ("firstfix", Some(board)) => match duration(given).filter(|s| *s <= 86_400) {
            Some(seconds) => {
                board.first_fix = seconds;
                "OK".to_owned()
            }
            None => "Error, invalid first fix timeout".to_owned(),
        },
        _ => "Unknown command".to_owned(),
    }
}

/// Seconds as the firmware's console takes them: a number, and `s`, `m`,
/// `h` or `d` after it, or nothing.
fn duration(text: &str) -> Option<u32> {
    let (number, unit) = match text.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((at, _)) => text.split_at(at),
        None => (text, ""),
    };
    let times = match unit {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => return None,
    };
    number.parse::<u32>().ok()?.checked_mul(times)
}

/// A number as the firmware's `ftoa` writes it: one decimal at least.
fn number(n: f64) -> String {
    let text = format!("{n:.6}");
    let text = text.trim_end_matches('0');
    if text.ends_with('.') {
        format!("{text}0")
    } else {
        text.to_owned()
    }
}

fn said(node: &mut Contact, neighbours: &str, clock: u32, command: &str) -> Option<String> {
    if node.ways.settings.is_empty() {
        let defaults = defaults(node);
        node.ways.settings = defaults
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
    }
    let mut words = command.splitn(2, ' ');
    let head = words.next().unwrap_or_default();
    let rest = words.next().unwrap_or_default();
    Some(match head {
        "reboot" | "poweroff" | "shutdown" => return None,
        "ver" => "v1.19.0-fake (Build: 3-Dec-2026)".to_owned(),
        "board" => "Fake Board".to_owned(),
        // As the firmware: set to the time the command was sent at, a
        // second on, only forward.
        "clock" if rest == "sync" => set_clock(
            node,
            clock,
            clock.saturating_add(1),
            "ERR: clock cannot go backwards",
        ),
        "clock" => utc(clock.saturating_sub(node.ways.behind)),
        // Set to the seconds given, as apps sync it; also only forward.
        "time" => set_clock(
            node,
            clock,
            rest.trim().parse().unwrap_or(0),
            "(ERR: clock cannot go backwards)",
        ),
        "neighbors" => neighbours.to_owned(),
        // As the firmware: by as many whole bytes as are given, none for
        // every one.
        "neighbor.remove" => match hex(rest) {
            Some(start) => {
                node.ways.forgotten.push(start);
                "OK".to_owned()
            }
            None => "ERR: bad pubkey".to_owned(),
        },
        "advert.zerohop" => "OK - zerohop advert sent".to_owned(),
        "advert" => "OK - Advert sent".to_owned(),
        "clear" if rest == "stats" => "(OK - stats reset)".to_owned(),
        // A repeater's alone.
        "discover.neighbors" if node.kind == 2 => "OK - Discover sent".to_owned(),
        "setperm" => setperm(node, rest).to_owned(),
        "region" => region(node, rest),
        "password" if !rest.is_empty() => {
            if rest == node.ways.guest_password || rest == node.ways.read_only_password {
                "Error, must differ from guest and ro passwords".to_owned()
            } else {
                node.ways.admin_password = rest.to_owned();
                saved(node);
                format!("password now: {rest}")
            }
        }
        "powersaving" => match rest {
            "on" => {
                node.ways.settings.insert("powersaving".into(), "on".into());
                saved(node);
                "on - After 2 minutes".to_owned()
            }
            "off" => {
                node.ways
                    .settings
                    .insert("powersaving".into(), "off".into());
                saved(node);
                "off".to_owned()
            }
            _ => node.ways.settings["powersaving"].clone(),
        },
        "gps" => gps(node, rest),
        "get" => get(node, rest),
        "set" => set(node, rest),
        _ => "Unknown command".to_owned(),
    })
}

fn get(node: &Contact, key: &str) -> String {
    let value = match key {
        "name" => node.name.clone(),
        "lat" => number(f64::from(node.lat) / 1e6),
        "lon" => number(f64::from(node.lon) / 1e6),
        "guest.password" => node.ways.guest_password.clone(),
        "ro.password" => node.ways.read_only_password.clone(),
        "role" => role(node).to_owned(),
        "public.key" => node.key.iter().map(|b| format!("{b:02X}")).collect(),
        "adc.multiplier" => {
            return match &node.ways.board {
                Some(board) if board.adc_multiplier > 0.0 => {
                    format!("> {:.3}", board.adc_multiplier)
                }
                Some(_) => format!("> {:.3}", crate::radio::BOARD_ADC_MULTIPLIER),
                None => "Error: unsupported".to_owned(),
            };
        }
        "owner.info" => node.ways.settings[key].replace('\n', "|"),
        "powersaving" => return format!("??: {key}"),
        _ => match node.ways.settings.get(key) {
            Some(value) => value.clone(),
            None => return format!("??: {key}"),
        },
    };
    format!("> {value}")
}

/// A region's name as the firmware finds it by: with no `#` before.
fn bare(name: &str) -> &str {
    name.strip_prefix('#').unwrap_or(name)
}

/// The `region` commands, as `CommonCLI::handleRegionCmd` answers them, on
/// the regions it keeps, those `regions` lists to begin with; saved, the
/// names it floods in are those it tells when asked.
fn region(node: &mut Contact, rest: &str) -> String {
    let listed = node.ways.regions.clone();
    let map = node.ways.region_map.get_or_insert_with(|| {
        let mut map = crate::radio::RegionMap::default();
        for name in listed.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            if name == "*" {
                map.wildcard_flood = true;
            } else {
                map.regions.push((name.to_owned(), None, true));
            }
        }
        map
    });
    // By as much of its name as given, a whole one first; the wildcard
    // none of them.
    let find = |map: &crate::radio::RegionMap, prefix: &str| -> Option<Option<usize>> {
        if prefix == "*" {
            return Some(None);
        }
        let prefix = bare(prefix);
        map.regions
            .iter()
            .position(|(n, ..)| bare(n) == prefix)
            .or_else(|| {
                map.regions
                    .iter()
                    .rposition(|(n, ..)| bare(n).starts_with(prefix))
            })
            .map(Some)
    };
    let name_of = |map: &crate::radio::RegionMap, at: Option<usize>| {
        at.map_or_else(|| "*".to_owned(), |at| map.regions[at].0.clone())
    };
    let words: Vec<&str> = rest.split_whitespace().collect();
    match words.as_slice() {
        [] => export(map),
        ["save"] => {
            let mut allowed: Vec<String> = Vec::new();
            if map.wildcard_flood {
                allowed.push("*".to_owned());
            }
            allowed.extend(
                map.regions
                    .iter()
                    .filter(|(_, _, flood)| *flood)
                    .map(|(n, ..)| bare(n).to_owned()),
            );
            node.ways.regions = allowed.join(",");
            "OK".to_owned()
        }
        [how @ ("allowf" | "denyf"), name, ..] => match find(map, name) {
            Some(at) => {
                let flood = *how == "allowf";
                match at {
                    Some(at) => map.regions[at].2 = flood,
                    None => map.wildcard_flood = flood,
                }
                "OK".to_owned()
            }
            None => "Err - unknown region".to_owned(),
        },
        // Those it floods in, or not, by name, a comma between: those that
        // do not fit left out, as the firmware does.
        ["list", which, ..] => {
            let flooding = match *which {
                "allowed" => true,
                "denied" => false,
                _ => return "Err - use 'allowed' or 'denied'".to_owned(),
            };
            let mut out = String::new();
            if map.wildcard_flood == flooding {
                out.push_str("*,");
            }
            for (name, _, flood) in &map.regions {
                let name = bare(name);
                if *flood == flooding && out.len() + name.len() + 2 < 160 {
                    out.push_str(name);
                    out.push(',');
                }
            }
            out.pop();
            if out.is_empty() {
                "-none-".to_owned()
            } else {
                out
            }
        }
        // One, its parent's name if not the wildcard, and F if it floods.
        ["get", name, ..] => match find(map, name) {
            Some(Some(at)) => {
                let (name, parent, flood) = &map.regions[at];
                let flood = if *flood { "F" } else { "" };
                let parent = parent.as_ref().and_then(|p| {
                    map.regions
                        .iter()
                        .find(|(n, ..)| bare(n) == bare(p))
                        .map(|(n, ..)| n.clone())
                });
                match parent {
                    Some(parent) => format!(" {name} ({parent}) {flood}"),
                    None => format!(" {name} {flood}"),
                }
            }
            _ => "Err - not found".to_owned(),
        },
        ["home"] => format!(" home is {}", map.home.as_deref().map_or("*", bare)),
        ["home", name, ..] => match find(map, name) {
            Some(at) => {
                let name = name_of(map, at);
                map.home = at.map(|_| name.clone());
                format!(" home is now {name}")
            }
            None => "Err - unknown region".to_owned(),
        },
        ["default"] => format!(
            " default scope is {}",
            map.default.as_deref().map_or("<null>", bare)
        ),
        ["default", "<null>", ..] => {
            map.default = None;
            " default scope is now <null>".to_owned()
        }
        ["default", name, ..] => {
            let at = match find(map, name) {
                Some(Some(at)) => at,
                _ => {
                    map.regions.push(((*name).to_owned(), None, true));
                    map.regions.len() - 1
                }
            };
            map.regions[at].2 = true;
            map.default = Some(map.regions[at].0.clone());
            format!(" default scope is now {}", map.regions[at].0)
        }
        ["put", name, parent @ ..] => {
            let parent = match parent.first() {
                Some(parent) => match find(map, parent) {
                    Some(at) => at.map(|at| map.regions[at].0.clone()),
                    None => return "Err - unknown parent".to_owned(),
                },
                None => None,
            };
            let fine = name.len() <= 30
                && name.bytes().all(|c| {
                    c == b'-' || c == b'$' || c == b'#' || c.is_ascii_digit() || c >= b'A'
                });
            let had = map.regions.iter().position(|(n, ..)| bare(n) == bare(name));
            match had {
                _ if !fine => return "Err - unable to put".to_owned(),
                Some(_) if parent.as_deref().map(bare) == Some(bare(name)) => {
                    return "Err - unable to put".to_owned();
                }
                Some(at) => {
                    map.regions[at].1 = parent;
                    map.regions[at].2 = true;
                }
                None if map.regions.len() >= 32 => return "Err - unable to put".to_owned(),
                None => map.regions.push(((*name).to_owned(), parent, true)),
            }
            "OK - (flood allowed)".to_owned()
        }
        ["remove", name, ..] => {
            let Some(at) = map.regions.iter().position(|(n, ..)| bare(n) == bare(name)) else {
                return "Err - not found".to_owned();
            };
            let own = map.regions[at].0.clone();
            if map
                .regions
                .iter()
                .any(|(_, parent, _)| parent.as_deref().map(bare) == Some(bare(&own)))
            {
                return "Err - not empty".to_owned();
            }
            map.regions.remove(at);
            "OK".to_owned()
        }
        _ => "Err - ??".to_owned(),
    }
}

/// The tree `region` says: a line each, as deep as so many spaces, `^`
/// after its home, ` F` after one it floods in; cut at 159, as a reply is.
fn export(map: &crate::radio::RegionMap) -> String {
    fn under(map: &crate::radio::RegionMap, parent: Option<&str>, depth: usize, out: &mut String) {
        for (name, above, flood) in &map.regions {
            if above.as_deref().map(bare) == parent {
                let home = map.home.as_deref().map(bare) == Some(bare(name));
                out.push_str(&" ".repeat(depth));
                out.push_str(bare(name));
                out.push_str(if home { "^" } else { "" });
                out.push_str(if *flood { " F\n" } else { "\n" });
                under(map, Some(bare(name)), depth + 1, out);
            }
        }
    }
    let mut out = String::from("*");
    out.push_str(if map.home.is_none() { "^" } else { "" });
    out.push_str(if map.wildcard_flood { " F\n" } else { "\n" });
    under(map, None, 1, &mut out);
    let mut cut = out.len().min(159);
    while !out.is_char_boundary(cut) {
        cut -= 1;
    }
    out.truncate(cut);
    out
}

/// `setperm <key> <bits>`, as `ClientACL::applyPermissions` takes it: a
/// guest's bits take one out, found by as much of its key as given; any
/// other puts one in, or changes it, by its whole key.
fn setperm(node: &mut Contact, rest: &str) -> &'static str {
    let Some((hex, bits)) = rest.split_once(' ') else {
        return "Err - bad params";
    };
    let hex = &hex[..hex.len().min(64)];
    let key: Option<Vec<u8>> = hex
        .len()
        .is_multiple_of(2)
        .then(|| {
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
                .collect()
        })
        .flatten();
    let Some(key) = key.filter(|k| !k.is_empty()) else {
        return "Err - bad pubkey";
    };
    // As `atoi`, into a byte.
    let digits: String = bits
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    let bits = digits.parse::<u32>().unwrap_or(0).to_le_bytes()[0];
    let acl = node.ways.acl.get_or_insert_with(Vec::new);
    if bits & 3 == 0 {
        let Some(at) = acl.iter().position(|(k, _)| k.starts_with(&key)) else {
            return "Err - invalid params";
        };
        acl.remove(at);
    } else {
        let Ok(key) = <[u8; 32]>::try_from(key.as_slice()) else {
            return "Err - invalid params";
        };
        match acl.iter_mut().find(|(k, _)| *k == key) {
            Some(listed) => listed.1 = bits,
            None => acl.push((key, bits)),
        }
    }
    "OK"
}

/// Its settings saved, as the firmware does each time: its local adverts,
/// at less than an hour, turned off by it, as set by hand now.
fn saved(node: &mut Contact) {
    let local = node
        .ways
        .settings
        .get("advert.interval")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if local > 0 && local < 60 {
        node.ways
            .settings
            .insert("advert.interval".into(), "0".into());
    }
}

fn set(node: &mut Contact, config: &str) -> String {
    let (key, value) = config.split_once(' ').unwrap_or((config, ""));
    let number = |low: f64, high: f64| {
        value
            .parse::<f64>()
            .ok()
            .filter(|n| (low..=high).contains(n))
    };
    let whole = |low: i64, high: i64| {
        value
            .parse::<i64>()
            .ok()
            .filter(|n| (low..=high).contains(n))
    };
    let keep = |node: &mut Contact, text: String| {
        node.ways.settings.insert(key.to_owned(), text);
    };
    let answer = match key {
        // As the firmware: what does not read as a number, 0, its board's.
        "adc.multiplier" => match node.ways.board.as_mut() {
            None => "Error: unsupported".to_owned(),
            Some(board) => {
                board.adc_multiplier = value.trim().parse::<f32>().unwrap_or(0.0).clamp(0.0, 10.0);
                if board.adc_multiplier == 0.0 {
                    "OK - using default board multiplier".to_owned()
                } else {
                    format!("OK - multiplier set to {:.3}", board.adc_multiplier)
                }
            }
        },
        "name" if !value.is_empty() && !value.contains(['[', ']', '\\', ':', ',', '?', '*']) => {
            node.name = value.to_owned();
            "OK".to_owned()
        }
        "name" => "Error, bad chars".to_owned(),
        "lat" | "lon" => {
            let degrees = value.parse::<f64>().unwrap_or(0.0);
            #[allow(clippy::cast_possible_truncation)]
            let millionths = (degrees * 1e6).round() as i32;
            if key == "lat" {
                node.lat = millionths;
            } else {
                node.lon = millionths;
            }
            "OK".to_owned()
        }
        "owner.info" => {
            keep(node, value.replace('|', "\n"));
            "OK".to_owned()
        }
        "advert.loc" if matches!(value, "none" | "share" | "prefs") => {
            keep(node, value.to_owned());
            "OK".to_owned()
        }
        "advert.loc" => "Error, invalid policy".to_owned(),
        "advert.interval" => match whole(0, 240) {
            Some(mins) if mins == 0 || mins >= 60 => {
                keep(node, (mins / 2 * 2).to_string());
                "OK".to_owned()
            }
            _ => "Error: interval range is 60-240 minutes".to_owned(),
        },
        "flood.advert.interval" => match whole(0, 168) {
            Some(hours) if hours == 0 || hours >= 3 => {
                keep(node, hours.to_string());
                "OK".to_owned()
            }
            _ => "Error: interval range is 3-168 hours".to_owned(),
        },
        "radio" => {
            let parts: Vec<&str> = value.split(',').map(str::trim).collect();
            let ok = parts.len() == 4
                && parts[0]
                    .parse::<f64>()
                    .is_ok_and(|f| (150.0..=2500.0).contains(&f))
                && parts[1]
                    .parse::<f64>()
                    .is_ok_and(|b| (7.0..=500.0).contains(&b))
                && parts[2].parse::<u8>().is_ok_and(|s| (5..=12).contains(&s))
                && parts[3].parse::<u8>().is_ok_and(|c| (5..=8).contains(&c));
            if ok {
                keep(node, parts.join(","));
                "OK - reboot to apply".to_owned()
            } else {
                "Error, invalid radio params".to_owned()
            }
        }
        "tx" => match whole(-9, 30) {
            Some(dbm) => {
                keep(node, dbm.to_string());
                "OK".to_owned()
            }
            None => "Error, invalid power".to_owned(),
        },
        "af" => match number(0.0, 9.0) {
            Some(n) => {
                keep(node, self::number(n));
                "OK".to_owned()
            }
            None => "ERROR: af must be 0-9".to_owned(),
        },
        "rxdelay" => match number(0.0, 20.0) {
            Some(n) => {
                keep(node, self::number(n));
                "OK".to_owned()
            }
            None => "Error, must be 0-20".to_owned(),
        },
        "txdelay" | "direct.txdelay" => match number(0.0, 2.0) {
            Some(n) => {
                keep(node, self::number(n));
                "OK".to_owned()
            }
            None => "Error, must be 0-2".to_owned(),
        },
        "int.thresh" | "multi.acks" => match whole(0, 255) {
            Some(n) => {
                keep(node, n.to_string());
                "OK".to_owned()
            }
            None => "Error".to_owned(),
        },
        "agc.reset.interval" => match whole(0, 1020) {
            Some(n) => {
                let rounded = n / 4 * 4;
                keep(node, rounded.to_string());
                format!("OK - interval rounded to {rounded}")
            }
            None => "Error".to_owned(),
        },
        "path.hash.mode" => match whole(0, 2) {
            Some(n) => {
                keep(node, n.to_string());
                "OK".to_owned()
            }
            None => "Error, must be 0,1, or 2".to_owned(),
        },
        "cad" | "radio.rxgain" | "allow.read.only" => {
            keep(
                node,
                if value.starts_with("on") { "on" } else { "off" }.to_owned(),
            );
            "OK".to_owned()
        }
        "repeat" => {
            let on = !value.starts_with("off");
            keep(node, if on { "on" } else { "off" }.to_owned());
            if on {
                "OK - repeat is now ON".to_owned()
            } else {
                "OK - repeat is now OFF".to_owned()
            }
        }
        "flood.max" | "flood.max.advert" | "flood.max.unscoped" => match whole(0, 64) {
            Some(n) => {
                keep(node, n.to_string());
                "OK".to_owned()
            }
            None => "Error, max 64".to_owned(),
        },
        "loop.detect" if matches!(value, "off" | "minimal" | "moderate" | "strict") => {
            keep(node, value.to_owned());
            "OK".to_owned()
        }
        "loop.detect" => "Error, must be: off, minimal, moderate, or strict".to_owned(),
        "guest.password" => {
            if !value.is_empty()
                && (value == node.ways.admin_password || value == node.ways.read_only_password)
            {
                "Error, must differ from admin and ro passwords".to_owned()
            } else {
                node.ways.guest_password = value.to_owned();
                "OK".to_owned()
            }
        }
        "ro.password" => {
            if !value.is_empty()
                && (value == node.ways.admin_password || value == node.ways.guest_password)
            {
                "Error, must differ from admin and guest passwords".to_owned()
            } else {
                node.ways.read_only_password = value.to_owned();
                "OK".to_owned()
            }
        }
        _ => return format!("unknown config: {config}"),
    };
    if answer.starts_with("OK") {
        saved(node);
    }
    answer
}

/// Bytes written in hex, two digits each.
fn hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeater() -> Contact {
        let mut ways = crate::radio::Ways::of_kind(2);
        ways.admin_password = "admin".into();
        Contact {
            key: [7; 32],
            kind: 2,
            flags: 0,
            out_path_len: 0,
            out_path: [0; 64],
            name: "Tower".into(),
            last_advert: 0,
            lat: 0,
            lon: 0,
            last_modified: 0,
            ways,
        }
    }

    #[test]
    fn its_console_keeps_what_is_set_and_says_back_the_prefix() {
        let mut node = repeater();
        let mut ask = |command: &str| answer(&mut node, "", 0, command);
        assert_eq!(ask("a1|get name").as_deref(), Some("a1|> Tower"));
        assert_eq!(ask("get tx").as_deref(), Some("> 22"));
        assert_eq!(ask("zz|set tx 10").as_deref(), Some("zz|OK"));
        assert_eq!(ask("get tx").as_deref(), Some("> 10"));
        assert_eq!(
            ask("set radio 869.525,250,11,5").as_deref(),
            Some("OK - reboot to apply")
        );
        assert_eq!(ask("get radio").as_deref(), Some("> 869.525,250,11,5"));
        assert_eq!(ask("set flood.max 65").as_deref(), Some("Error, max 64"));
        assert_eq!(ask("get foo").as_deref(), Some("??: foo"));
        assert_eq!(ask("b2|reboot"), None);
        // Any change turns its local adverts off below an hour.
        assert_eq!(ask("get advert.interval").as_deref(), Some("> 0"));
        assert_eq!(ask("set name Torre").as_deref(), Some("OK"));
        assert_eq!(ask("password x").as_deref(), Some("password now: x"));
        assert_eq!(
            ask("set guest.password x").as_deref(),
            Some("Error, must differ from admin and ro passwords")
        );
        assert_eq!(
            ask("powersaving on").as_deref(),
            Some("on - After 2 minutes")
        );
        assert_eq!(ask("powersaving").as_deref(), Some("on"));
        assert_eq!(node.name, "Torre");
        assert_eq!(node.ways.admin_password, "x");
    }

    #[test]
    fn its_gps_and_battery_reading_are_there_on_a_board_with_them() {
        let mut node = repeater();
        let ask = |node: &mut Contact, command: &str| answer(node, "", 0, command);
        // Without: errors, as the firmware's, but for how often it looks.
        assert_eq!(
            ask(&mut node, "gps").as_deref(),
            Some("Error, gps provider not found")
        );
        assert_eq!(
            ask(&mut node, "gps on").as_deref(),
            Some("Error, gps toggle not found")
        );
        assert_eq!(
            ask(&mut node, "gps period").as_deref(),
            Some("> 0 (continuous)")
        );
        assert_eq!(
            ask(&mut node, "gps firstfix").as_deref(),
            Some("Error, gps provider not found")
        );
        assert_eq!(
            ask(&mut node, "get adc.multiplier").as_deref(),
            Some("Error: unsupported")
        );
        assert_eq!(
            ask(&mut node, "set adc.multiplier 1.5").as_deref(),
            Some("Error: unsupported")
        );
        // With: on from the factory, and each kept as set.
        node.ways.board = Some(crate::radio::Board {
            gps_on: true,
            ..crate::radio::Board::default()
        });
        assert_eq!(
            ask(&mut node, "gps").as_deref(),
            Some("> on, active, no fix, continuous")
        );
        assert_eq!(ask(&mut node, "gps off").as_deref(), Some("OK"));
        assert_eq!(ask(&mut node, "gps").as_deref(), Some("> off, continuous"));
        assert_eq!(ask(&mut node, "gps period 5m").as_deref(), Some("OK"));
        assert_eq!(ask(&mut node, "gps period").as_deref(), Some("> 300"));
        assert_eq!(
            ask(&mut node, "gps").as_deref(),
            Some("> on, waiting, no fix, periodic (300s)")
        );
        assert_eq!(
            ask(&mut node, "gps period 5x").as_deref(),
            Some("Error, invalid gps period")
        );
        assert_eq!(
            ask(&mut node, "gps firstfix").as_deref(),
            Some("> 0 (no limit)")
        );
        assert_eq!(
            ask(&mut node, "gps firstfix 2d").as_deref(),
            Some("Error, invalid first fix timeout")
        );
        assert_eq!(ask(&mut node, "gps firstfix 90").as_deref(), Some("OK"));
        assert_eq!(ask(&mut node, "gps firstfix").as_deref(), Some("> 90"));
        assert_eq!(
            ask(&mut node, "get adc.multiplier").as_deref(),
            Some("> 2.000")
        );
        assert_eq!(
            ask(&mut node, "set adc.multiplier 1.5").as_deref(),
            Some("OK - multiplier set to 1.500")
        );
        assert_eq!(
            ask(&mut node, "get adc.multiplier").as_deref(),
            Some("> 1.500")
        );
        assert_eq!(
            ask(&mut node, "set adc.multiplier 0").as_deref(),
            Some("OK - using default board multiplier")
        );
    }

    #[test]
    fn its_clock_is_set_only_forward_as_the_firmware_writes_it() {
        let mut node = repeater();
        node.ways.behind = 600;
        // 13 Dec 2026, 10:00 UTC.
        let clock = 1_797_156_000;
        let mut ask = |command: &str| answer(&mut node, "", clock, command);
        assert_eq!(ask("clock").as_deref(), Some("09:50 - 13/12/2026 UTC"));
        assert_eq!(
            ask("time 1797155700").as_deref(),
            Some("OK - clock set: 09:55 - 13/12/2026 UTC")
        );
        assert_eq!(
            ask("time 1797155000").as_deref(),
            Some("(ERR: clock cannot go backwards)")
        );
        assert_eq!(
            ask("clock sync").as_deref(),
            Some("OK - clock set: 10:00 - 13/12/2026 UTC")
        );
        assert_eq!(
            ask("time 1797156000").as_deref(),
            Some("(ERR: clock cannot go backwards)")
        );
        assert_eq!(ask("clock").as_deref(), Some("10:00 - 13/12/2026 UTC"));
        assert_eq!(utc(951_782_400), "00:00 - 29/2/2000 UTC");
    }

    #[test]
    fn its_access_list_takes_whole_keys_in_and_any_start_out() {
        let mut node = repeater();
        let whole = "ab".repeat(32);
        let mut ask = |command: &str| answer(&mut node, "", 0, command);
        assert_eq!(
            ask(&format!("a1|setperm {whole} 2")).as_deref(),
            Some("a1|OK")
        );
        assert_eq!(ask(&format!("setperm {whole} 67")).as_deref(), Some("OK"));
        // In by a start of its key, no.
        assert_eq!(
            ask("setperm cdcdcdcdcdcd 1").as_deref(),
            Some("Err - invalid params")
        );
        assert_eq!(ask("setperm zz 1").as_deref(), Some("Err - bad pubkey"));
        assert_eq!(ask("setperm abab").as_deref(), Some("Err - bad params"));
        assert_eq!(node.ways.acl, Some(vec![([0xab; 32], 67)]));
        let mut ask = |command: &str| answer(&mut node, "", 0, command);
        assert_eq!(ask("setperm abababababab 0").as_deref(), Some("OK"));
        assert_eq!(
            ask("setperm abababababab 0").as_deref(),
            Some("Err - invalid params")
        );
        assert_eq!(node.ways.acl, Some(vec![]));
    }

    #[test]
    fn it_forgets_neighbours_by_the_start_of_their_keys() {
        let mut node = repeater();
        let mut other = repeater();
        other.key = [0xab; 32];
        assert!(node.hears(&other));
        assert_eq!(
            answer(&mut node, "", 0, "neighbor.remove abc").as_deref(),
            Some("ERR: bad pubkey")
        );
        assert_eq!(
            answer(&mut node, "", 0, "neighbor.remove cdcdcdcd").as_deref(),
            Some("OK")
        );
        assert!(node.hears(&other));
        assert_eq!(
            answer(&mut node, "", 0, "neighbor.remove abababab").as_deref(),
            Some("OK")
        );
        assert!(!node.hears(&other));
        // None, every one.
        other.key = [0x12; 32];
        assert!(node.hears(&other));
        assert_eq!(
            answer(&mut node, "", 0, "neighbor.remove ").as_deref(),
            Some("OK")
        );
        assert!(!node.hears(&other));
    }

    #[test]
    fn its_regions_are_a_tree_it_changes_and_saves() {
        let mut node = repeater();
        node.ways.regions = "*,galicia".into();
        let mut ask = |command: &str| answer(&mut node, "", 0, command).unwrap_or_default();
        assert_eq!(ask("a1|region"), "a1|*^ F\n galicia F\n");
        assert_eq!(ask("region put #coruna galicia"), "OK - (flood allowed)");
        assert_eq!(ask("region put lugo nowhere"), "Err - unknown parent");
        assert_eq!(ask("region denyf coru"), "OK");
        assert_eq!(ask("region home galicia"), " home is now galicia");
        assert_eq!(ask("region default"), " default scope is <null>");
        assert_eq!(ask("region default iberia"), " default scope is now iberia");
        assert_eq!(ask("region"), "* F\n galicia^ F\n  coruna\n iberia F\n");
        assert_eq!(ask("region remove galicia"), "Err - not empty");
        assert_eq!(ask("region remove coruna"), "OK");
        assert_eq!(ask("region remove coruna"), "Err - not found");
        assert_eq!(ask("region denyf *"), "OK");
        assert_eq!(ask("region save"), "OK");
        assert_eq!(node.ways.regions, "galicia,iberia");
    }
}
