//! `musubi-agent [--dry-run] [--config <path>]`: the agent without a window, for the
//! terminal. Status goes to stdout, one JSON object per line; logs go to stderr.
//!
//! `--read` prints the mouse's own settings and exits; `--set <key>=<value>` changes one
//! (saved in the mouse and read back) and prints the settings before and after. Keys:
//! `dpi1`.. `dpi3`, `preset`, `polling`, `response`, `profile`, `sleep` (minutes or
//! `never`), `button:<control>` (an action's label, or `code:0x1ff`), `reset-buttons`,
//! `wheel` (`notches` or `free`), `smartshift` (1 to 49, or `off`) and `thumb-reversed`
//! (`on` or `off`).

use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use musubi_agent::{Command, Event, Options};
use musubi_core::{Config, Step};
use musubi_devices::{Change, Sleep};
use serde_json::json;
use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();
    let (mut options, path, mode) = parse_options()?;
    if !matches!(mode, Mode::Run) {
        // Changing settings is no time to carry out button actions too.
        options.dry_run = true;
    }
    let (config, origin) = musubi_core::store::load(&path)?;
    let can_post = options.dry_run || musubi_platform::prepare();
    println!(
        "{}",
        json!({"event": "started", "dryRun": options.dry_run, "canPostInput": can_post, "config": path, "configOrigin": origin})
    );
    let labels = config.clone();
    let (sender, events) = mpsc::channel();
    let agent = musubi_agent::spawn(config, options, move |event| {
        let _ = sender.send(event);
    });
    match mode {
        Mode::Run => {
            musubi_agent::terminate::release_on_signal({
                let agent = agent.clone();
                move || agent.release()
            });
            for event in events {
                println!("{}", describe(&event, &labels));
            }
            Ok(())
        }
        Mode::Read => {
            println!("{}", describe(&wait_for_settings(&events)?, &labels));
            Ok(())
        }
        Mode::Set(change) => {
            // The first mouse whose settings answer is the one changed.
            let read = wait_for_settings(&events)?;
            println!("{}", describe(&read, &labels));
            let Event::Settings(device, _) = read else {
                unreachable!("wait_for_settings returns settings");
            };
            agent.send(Command::ChangeDevice(device.clone(), change));
            match changed(&events) {
                Ok(event) => {
                    println!("{}", describe(&event, &labels));
                    Ok(())
                }
                Err(error) => {
                    // The change may still have reached the mouse: show what it holds now.
                    eprintln!("{error}");
                    agent.send(Command::ReadDevice(device));
                    if let Ok(event) = wait_for_settings(&events) {
                        println!("{}", describe(&event, &labels));
                    }
                    std::process::exit(2);
                }
            }
        }
    }
}

enum Mode {
    Run,
    Read,
    Set(Change),
}

/// How long to wait for a sleeping mouse to be woken.
const WAKE_WAIT: Duration = Duration::from_secs(90);
/// A change is written, saved and read back well within this.
const CHANGE_WAIT: Duration = Duration::from_secs(10);
/// Reads queued before the change can answer first; the last one in this time is its.
const SETTLE: Duration = Duration::from_millis(1500);

fn wait_for_settings(events: &Receiver<Event>) -> anyhow::Result<Event> {
    let deadline = Instant::now() + WAKE_WAIT;
    let mut told = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(left) {
            Ok(event @ Event::Settings(..)) => return Ok(event),
            Ok(Event::SettingsFailed(_, error)) if !told => {
                eprintln!("{error}\nClick or scroll the mouse to wake it; waiting.");
                told = true;
            }
            Ok(_) => {}
            Err(_) => anyhow::bail!(
                "the mouse did not answer within {} seconds",
                WAKE_WAIT.as_secs()
            ),
        }
    }
}

fn changed(events: &Receiver<Event>) -> anyhow::Result<Event> {
    let sent = Instant::now();
    let mut last = None;
    while sent.elapsed() < CHANGE_WAIT {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::SettingsFailed(_, error)) => anyhow::bail!("not changed: {error}"),
            Ok(event @ Event::Settings(..)) => last = Some(event),
            _ => {}
        }
        if sent.elapsed() > SETTLE
            && let Some(event) = last.take()
        {
            return Ok(event);
        }
    }
    anyhow::bail!("the mouse did not confirm the change in time")
}

fn parse_change(text: &str) -> anyhow::Result<Change> {
    if text == "reset-buttons" {
        return Ok(Change::ResetBindings);
    }
    let (key, value) = text
        .split_once('=')
        .ok_or_else(|| anyhow::anyhow!("--set takes <key>=<value>, got {text}"))?;
    let number = || {
        value
            .parse::<u16>()
            .map_err(|_| anyhow::anyhow!("{key} takes a number, got {value}"))
    };
    let index = |n: u16| {
        usize::from(n)
            .checked_sub(1)
            .ok_or_else(|| anyhow::anyhow!("{key} counts from 1"))
    };
    Ok(match key {
        "dpi1" | "dpi2" | "dpi3" => Change::DpiPreset {
            preset: index(key[3..].parse()?)?,
            dpi: number()?,
        },
        "preset" => Change::ActivePreset(index(number()?)?),
        "polling" => Change::PollingRate(number()?),
        "response" => Change::Debounce(u8::try_from(number()?)?),
        "profile" => Change::Profile(u8::try_from(number()?)?),
        "sleep" if value == "never" => Change::Sleep(Sleep::Never),
        "sleep" => Change::Sleep(Sleep::Minutes(u8::try_from(number()?)?)),
        "wheel" => Change::Ratchet(match value {
            "notches" => true,
            "free" => false,
            _ => anyhow::bail!("wheel takes notches or free, got {value}"),
        }),
        "smartshift" if value == "off" => Change::SmartShift(None),
        "smartshift" => Change::SmartShift(Some(u8::try_from(number()?)?)),
        "thumb-reversed" => Change::ThumbReversed(match value {
            "on" => true,
            "off" => false,
            _ => anyhow::bail!("thumb-reversed takes on or off, got {value}"),
        }),
        _ if key.starts_with("button:") => {
            let wanted = &key["button:".len()..];
            let limits = musubi_devices::catalog()
                .into_iter()
                .find_map(|device| device.limits)
                .ok_or_else(|| anyhow::anyhow!("no mouse here can remap its buttons"))?;
            let control = *limits
                .remappable
                .iter()
                .find(|name| name.eq_ignore_ascii_case(wanted))
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "{wanted} cannot be remapped; these can: {:?}",
                        limits.remappable
                    )
                })?;
            let action = match value.strip_prefix("code:") {
                Some(code) => u16::from_str_radix(code.trim_start_matches("0x"), 16)?,
                None => limits
                    .actions
                    .iter()
                    .find(|action| action.label.eq_ignore_ascii_case(value))
                    .map(|action| action.code)
                    .ok_or_else(|| anyhow::anyhow!("unknown action {value}"))?,
            };
            Change::Binding { control, action }
        }
        _ => anyhow::bail!("unknown setting {key}"),
    })
}

fn describe(event: &Event, config: &Config) -> serde_json::Value {
    match event {
        Event::Connected(device) => {
            let bindings = config.bindings(&device.id);
            let controls: Vec<_> = device
                .controls
                .iter()
                .map(|control| {
                    json!({"name": control.name, "bit": control.bit, "assigned": bindings.get(&control.bit).map(musubi_core::Binding::label)})
                })
                .collect();
            json!({"event": "connected", "id": device.id, "name": device.name, "controls": controls})
        }
        Event::Disconnected(device) => json!({"event": "disconnected", "device": device}),
        Event::ProfileInUse(app) => json!({"event": "profile", "app": app}),
        Event::Buttons(device, mask) => json!({"event": "buttons", "device": device, "mask": mask}),
        Event::Step { step, carried_out } => {
            let (kind, action) = match step {
                Step::Press(action) => ("press", action),
                Step::Release(action) => ("release", action),
                Step::Glide(frame) => {
                    return json!({"event": "glide", "axis": format!("{:?}", frame.axis), "phase": format!("{:?}", frame.phase), "progress": frame.progress, "speed": frame.speed, "carriedOut": carried_out});
                }
            };
            json!({"event": "action", "step": kind, "action": action.label(), "carriedOut": carried_out})
        }
        Event::Settings(_, settings) => {
            let bindings: serde_json::Map<String, serde_json::Value> = settings
                .bindings
                .iter()
                .map(|(control, code)| {
                    (
                        (*control).to_owned(),
                        json!(musubi_devices::device_action_label(*code)),
                    )
                })
                .collect();
            json!({
                "event": "settings",
                "dpiPresets": settings.dpi_presets,
                "activePreset": settings.active_preset + 1,
                "pollingHz": settings.polling_hz,
                "debounceMs": settings.debounce_ms,
                "profile": settings.profile,
                "battery": settings.battery.map(|battery| json!({"percent": battery.percent, "charging": battery.charging})),
                "sleep": settings.sleep.map(|sleep| format!("{sleep:?}")),
                "onTheMouse": bindings,
                "wheel": settings.wheel.map(|wheel| json!({
                    "ratchet": wheel.smart_shift.map(|shift| shift.ratchet),
                    "smartShift": wheel.smart_shift.map(|shift| shift.threshold),
                    "thumbReversed": wheel.thumb_reversed,
                })),
            })
        }
        Event::SettingsFailed(device, error) => {
            json!({"event": "settingsFailed", "device": device, "error": error})
        }
    }
}

fn parse_options() -> anyhow::Result<(Options, PathBuf, Mode)> {
    let mut options = Options::default();
    let mut path = musubi_core::store::default_path()?;
    let mut mode = Mode::Run;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dry-run" => options.dry_run = true,
            "--read" => mode = Mode::Read,
            "--set" => {
                let change = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--set needs <key>=<value>"))?;
                mode = Mode::Set(parse_change(&change)?);
            }
            "--config" => {
                path = args
                    .next()
                    .map(PathBuf::from)
                    .ok_or_else(|| anyhow::anyhow!("--config needs a path"))?
            }
            other => anyhow::bail!(
                "unknown argument {other}; usage: musubi-agent [--dry-run] [--config <path>] [--read | --set <key>=<value>]"
            ),
        }
    }
    Ok((options, path, mode))
}
