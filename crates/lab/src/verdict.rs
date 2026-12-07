//! Plain-language Polish verdicts generated from statistics.

use crate::schema::OutcomeKind;
use crate::stats::{Comparison, DeltaStat, RateStat, Significance, Summary};

/// Below this many games conclusions are flagged as tentative.
const SMALL_SAMPLE: u64 = 30;

fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

fn pp(x: f64) -> String {
    format!("{:.0} pp", x * 100.0)
}

fn signed_pp(x: f64) -> String {
    format!("{:+.1} pp", x * 100.0)
}

/// "wygrywa X% gier wobec Y% przy równych szansach (±Z pp): ..."
fn versus_fair(rate: &RateStat) -> String {
    let fair = rate.baseline.unwrap_or(0.0);
    let verdict = match rate.significance {
        Significance::Above => "istotnie częściej niż przypadek",
        Significance::Below => "istotnie rzadziej niż przypadek",
        Significance::None => "nie da się odróżnić od przypadku",
    };
    format!(
        "wygrywa {} gier wobec {} przy równych szansach (±{}): {}.",
        pct(rate.rate),
        pct(fair),
        pp(rate.half_width()),
        verdict
    )
}

/// Verdicts for a [`Summary`].
pub fn summary_verdicts(s: &Summary) -> Vec<String> {
    let mut out = Vec::new();
    if s.games == 0 {
        out.push("Brak rozegranych gier.".to_string());
        return out;
    }
    if s.completed < SMALL_SAMPLE {
        out.push(format!(
            "Próba jest mała ({} ukończonych gier) – wnioski są orientacyjne.",
            s.completed
        ));
    }
    if s.errors > 0 {
        let mut line = format!("{} z {} gier zakończyło się błędem", s.errors, s.games);
        if s.step_limits > 0 {
            line.push_str(&format!(" (w tym {} przekroczyło limit kroków)", s.step_limits));
        }
        line.push('.');
        out.push(line);
    }

    match (&s.outcome, &s.coop) {
        (OutcomeKind::Coop, Some(coop)) => {
            out.push(format!(
                "Drużyna wygrywa {} gier (±{}).",
                pct(coop.win.rate),
                pp(coop.win.half_width())
            ));
            let losses: u64 = coop.loss_causes.values().sum();
            if let Some((cause, n)) = coop
                .loss_causes
                .iter()
                .max_by_key(|(cause, n)| (**n, std::cmp::Reverse((*cause).clone())))
            {
                out.push(format!(
                    "Najczęstsza przyczyna porażki: {} ({} porażek).",
                    cause,
                    pct(*n as f64 / losses as f64)
                ));
            }
        }
        _ => {
            for p in &s.profiles {
                if let Some(win) = &p.win {
                    out.push(format!("Profil „{}” {}", p.label, versus_fair(win)));
                }
            }
            let mut any_seat = false;
            for seat in &s.seats {
                if let Some(win) = seat.win.as_ref().filter(|w| w.significant) {
                    any_seat = true;
                    out.push(format!("Miejsce {} {}", seat.seat + 1, versus_fair(win)));
                }
            }
            if !any_seat && s.seats.iter().any(|seat| seat.win.is_some()) {
                out.push("Żadne miejsce przy stole nie ma istotnej przewagi.".to_string());
            }
            if let Some(t) = s.tie_rate {
                out.push(format!("Remisy: {} gier.", pct(t)));
            }
        }
    }

    if let Some(l) = &s.length {
        out.push(format!(
            "Średnia długość gry: {:.1} kroku (od {} do {}).",
            l.mean, l.min, l.max
        ));
    }
    out
}

fn delta_phrase(what: &str, d: &DeltaStat, as_rate: bool) -> String {
    let fmt = |x: f64| if as_rate { signed_pp(x) } else { format!("{x:+.2}") };
    let verdict = if !d.significant {
        "bez istotnej różnicy"
    } else if d.delta > 0.0 {
        "istotnie więcej"
    } else {
        "istotnie mniej"
    };
    format!("{what}: {} (±{}): {verdict}.", fmt(d.delta), {
        if as_rate {
            pp(d.ci_half)
        } else {
            format!("{:.2}", d.ci_half)
        }
    })
}

/// Verdicts for a [`Comparison`] (`b` relative to `a`).
pub fn comparison_verdicts(c: &Comparison) -> Vec<String> {
    let mut out = Vec::new();
    if c.paired_games == 0 {
        out.push("Brak wspólnych gier do porównania.".to_string());
        return out;
    }
    if c.paired_games < SMALL_SAMPLE {
        out.push(format!(
            "Porównano tylko {} wspólnych gier – wnioski są orientacyjne.",
            c.paired_games
        ));
    }
    if let Some(t) = &c.team {
        out.push(delta_phrase("Wygrane drużyny", t, true));
    }
    for p in &c.profiles {
        if let Some(w) = &p.win {
            out.push(delta_phrase(&format!("Profil „{}” – wygrane", p.label), w, true));
        }
        out.push(delta_phrase(
            &format!("Profil „{}” – średni wynik", p.label),
            &p.score,
            false,
        ));
    }
    out
}
