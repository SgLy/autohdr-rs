use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::Rule;
use crate::tray::WM_REFRESH;
use crate::{app, display, process};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone, PartialEq, Eq, Hash)]
struct RuleSlot {
    key: OsString,
    display: Option<u64>,
}

#[derive(PartialEq)]
struct ReportSnapshot {
    matched: usize,
    hdr: bool,
    error_count: usize,
}

pub fn spawn(window: usize) {
    thread::spawn(move || {
        let mut previous: HashMap<RuleSlot, bool> = HashMap::new();
        let mut topology: Option<Vec<u64>> = None;
        let mut reported: Option<ReportSnapshot> = None;

        loop {
            let rules = app::get().rules.clone();
            let last_matched = app::get().matched;
            let slots: Vec<(RuleSlot, &Rule)> = rules
                .iter()
                .map(|rule| {
                    (
                        RuleSlot {
                            key: rule.key(),
                            display: rule.display,
                        },
                        rule,
                    )
                })
                .collect();

            let running = match process::running_names() {
                Ok(names) => names,
                Err(code) => {
                    let error = format!("enumerating processes failed: error {code}");
                    let hdr = {
                        let mut state = app::get();
                        state.warn(error.clone());
                        state.hdr
                    };
                    publish(window, &mut reported, last_matched, hdr, vec![error]);
                    thread::sleep(POLL_INTERVAL);
                    continue;
                }
            };
            let matched = slots
                .iter()
                .filter(|(slot, _)| running.contains(&slot.key))
                .count();

            let targets = match display::targets() {
                Ok(targets) => targets,
                Err(code) => {
                    let error = format!("enumerating displays failed: error {code}");
                    let hdr = {
                        let mut state = app::get();
                        state.warn(error.clone());
                        state.hdr
                    };
                    publish(window, &mut reported, matched, hdr, vec![error]);
                    thread::sleep(POLL_INTERVAL);
                    continue;
                }
            };

            let mut errors = Vec::new();
            let mut active_targets = HashSet::new();
            for (slot, _) in &slots {
                if !running.contains(&slot.key) {
                    continue;
                }
                match slot.display {
                    Some(uid) => active_targets.extend(std::iter::once(uid)),
                    None => active_targets.extend(targets.iter().map(|target| target.uid)),
                }
            }

            for (slot, rule) in &slots {
                let active = running.contains(&slot.key);
                let was = previous.get(slot).copied().unwrap_or(false);
                if active && !was {
                    let result = display::apply(rule.display, true);
                    if result.is_empty() {
                        previous.insert(slot.clone(), true);
                    }
                    errors.extend(result);
                } else if !active && was {
                    if should_disable(slot.display, &active_targets) {
                        let result = display::apply(rule.display, false);
                        if result.is_empty() {
                            previous.insert(slot.clone(), false);
                        }
                        errors.extend(result);
                    } else {
                        previous.insert(slot.clone(), false);
                    }
                }
            }

            let removed: Vec<RuleSlot> = previous
                .iter()
                .filter(|(slot, was)| **was && !slots.iter().any(|(current, _)| current == *slot))
                .map(|(slot, _)| slot.clone())
                .collect();
            for slot in removed {
                if should_disable(slot.display, &active_targets) {
                    errors.extend(display::apply(slot.display, false));
                }
                previous.remove(&slot);
            }

            let current: Vec<u64> = targets.iter().map(|target| target.uid).collect();
            if topology.as_ref() != Some(&current) {
                if topology.is_some() {
                    for (slot, rule) in &slots {
                        if !running.contains(&slot.key) {
                            continue;
                        }
                        let result = display::apply(rule.display, true);
                        if result.is_empty() {
                            previous.insert(slot.clone(), true);
                        } else {
                            previous.insert(slot.clone(), false);
                        }
                        errors.extend(result);
                    }
                }
                topology = Some(current);
            }

            let hdr = targets.iter().any(|target| target.enabled);
            publish(window, &mut reported, matched, hdr, errors);
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn should_disable(select: Option<u64>, active_targets: &HashSet<u64>) -> bool {
    match select {
        Some(uid) => !active_targets.contains(&uid),
        None => active_targets.is_empty(),
    }
}

fn publish(
    window: usize,
    reported: &mut Option<ReportSnapshot>,
    matched: usize,
    hdr: bool,
    errors: Vec<String>,
) {
    let snapshot = ReportSnapshot {
        matched,
        hdr,
        error_count: errors.len(),
    };
    {
        let mut state = app::get();
        state.matched = matched;
        state.hdr = hdr;
        state.errors = errors;
    }
    if reported.as_ref() != Some(&snapshot) {
        *reported = Some(snapshot);
        unsafe { PostMessageW(window as HWND, WM_REFRESH, 0, 0) };
    }
}
