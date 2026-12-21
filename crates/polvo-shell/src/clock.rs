//! Relógio local sem dependência nova: TZif em std puro.
//!
//! Lê `/etc/localtime` (ou `$TZ` como caminho) e interpreta o
//! formato TZif v2 (transições + gmtoff). Sem arquivo de fuso, cai
//! para UTC e registra o motivo. A conversão civil (dias desde a
//! época → ano/mês/dia/dia da semana) é matemática inteira
//! (algoritmo de Howard Hinnant). Rótulos em pt-BR.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Hora local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// Dia da semana: 0 = domingo, 6 = sábado.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

const WEEKDAYS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const MONTHS: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];
const WEEKDAYS_FULL: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];
const MONTHS_FULL: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// Nome do mês por extenso (1–12).
pub fn month_name(month: u32) -> &'static str {
    MONTHS_FULL[(month.saturating_sub(1)) as usize % 12]
}

/// Dias no mês (ano bissexto incluído).
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Dia da semana (0=domingo) de uma data civil.
pub fn weekday_of(year: i32, month: u32, day: u32) -> u32 {
    // days_from_civil (Hinnant), inverso de civil_from_days.
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (days + 4).rem_euclid(7) as u32
}

impl LocalTime {
    /// "18:42".
    pub fn format_time(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    /// "18:42:07" (painel com segundos, Fase 6).
    pub fn format_time_with_seconds(&self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    /// "ter, 08 dez".
    pub fn format_date(&self) -> String {
        format!(
            "{}, {:02} {}",
            WEEKDAYS[self.weekday as usize % 7],
            self.day,
            MONTHS[(self.month.saturating_sub(1)) as usize % 12]
        )
    }

    /// "dom 20 dez  08:52" — o formato do painel no mockup
    /// (dia da semana, dia, mês, dois espaços, hora).
    pub fn format_panel(&self) -> String {
        format!(
            "{} {} {}  {}",
            WEEKDAYS[self.weekday as usize % 7],
            self.day,
            MONTHS[(self.month.saturating_sub(1)) as usize % 12],
            self.format_time()
        )
    }

    /// "domingo, 20 de dezembro" — data por extenso da
    /// tela de bloqueio (mockup Lock).
    pub fn format_long_date(&self) -> String {
        format!(
            "{}, {} de {}",
            WEEKDAYS_FULL[self.weekday as usize % 7],
            self.day,
            month_name(self.month)
        )
    }

    /// "ter, 08 dez 18:42".
    pub fn format_datetime(&self) -> String {
        format!("{} {}", self.format_date(), self.format_time())
    }
}

/// Dias desde a época → (ano, mês, dia, dia da semana 0=dom).
/// 1970-01-01 era quinta-feira (4, com domingo=0).
pub fn civil_from_days(days: i64) -> (i32, u32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y } as i32;
    let weekday = (days + 4).rem_euclid(7) as u32;
    (year, m, d, weekday)
}

/// Uma transição de fuso: a partir deste instante (s da época),
/// o offset passa a ser `offset_s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Transition {
    at: i64,
    offset_s: i32,
}

/// Relógio com fuso carregado de um arquivo TZif.
#[derive(Debug, Clone)]
pub struct Clock {
    transitions: Vec<Transition>,
    /// Offset antes da primeira transição (ou sempre, sem transições).
    initial_offset_s: i32,
    /// De onde veio o fuso (para log).
    pub source: String,
}

impl Clock {
    /// Carrega o fuso do sistema (`$TZ` como caminho, senão
    /// `/etc/localtime`, senão UTC).
    pub fn system() -> Self {
        if let Some(path) = tz_path_from_env() {
            if let Ok(clock) = Self::from_file(&path) {
                return clock;
            }
            log::warn!("relógio: não leu o fuso de {path:?}; tentando /etc/localtime");
        }
        Self::from_file(Path::new("/etc/localtime")).unwrap_or_else(|_| {
            log::warn!("relógio: sem arquivo de fuso; usando UTC");
            Self::utc()
        })
    }

    /// UTC, sem transições.
    pub fn utc() -> Self {
        Self {
            transitions: Vec::new(),
            initial_offset_s: 0,
            source: "UTC".to_string(),
        }
    }

    /// Carrega de um arquivo TZif.
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("não leu {path:?}: {e}"))?;
        Self::from_tzif_bytes(&bytes, path.to_string_lossy().into_owned())
    }

    /// Parse de bytes TZif (v1 ou v2+). Erro se o formato for inválido.
    pub fn from_tzif_bytes(bytes: &[u8], source: String) -> Result<Self, String> {
        if bytes.len() < 44 || &bytes[0..4] != b"TZif" {
            return Err("arquivo não é TZif".to_string());
        }
        let version = bytes[4];
        let be32 = |off: usize| -> u32 {
            u32::from_be_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
        };
        let counts = |off: usize| -> (u32, u32, u32, u32, u32, u32) {
            (
                be32(off),
                be32(off + 4),
                be32(off + 8),
                be32(off + 12),
                be32(off + 16),
                be32(off + 20),
            )
        };
        // Bloco v1 (sempre presente).
        let (isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt) = counts(20);
        let pos = 44usize;
        let v1_size = (timecnt as usize) * 4
            + (timecnt as usize)
            + (typecnt as usize) * 6
            + (charcnt as usize)
            + (leapcnt as usize) * 12
            + (isstdcnt as usize)
            + (isutcnt as usize);
        if version >= b'2' {
            // Bloco v2 depois do v1 (+ cabeçalho de 44 bytes).
            let v2_start = pos + v1_size;
            if bytes.len() < v2_start + 44 || &bytes[v2_start..v2_start + 4] != b"TZif" {
                return Err("TZif v2 sem segundo cabeçalho".to_string());
            }
            let (isutcnt2, isstdcnt2, leapcnt2, timecnt2, typecnt2, charcnt2) =
                counts(v2_start + 20);
            let mut p = v2_start + 44;
            let trans = read_transitions(bytes, &mut p, timecnt2, true)?;
            let types = read_types(bytes, &mut p, typecnt2)?;
            let _ = (isutcnt2, isstdcnt2, leapcnt2, charcnt2);
            return Ok(Self::from_parts(trans, types, source));
        }
        let mut p = pos;
        let trans = read_transitions(bytes, &mut p, timecnt, false)?;
        let types = read_types(bytes, &mut p, typecnt)?;
        let _ = (isutcnt, isstdcnt, leapcnt, charcnt);
        Ok(Self::from_parts(trans, types, source))
    }

    fn from_parts(trans: Vec<(i64, usize)>, types: Vec<i32>, source: String) -> Self {
        let initial = trans
            .first()
            .map(|&(_, idx)| types.get(idx).copied().unwrap_or(0))
            .unwrap_or_else(|| types.first().copied().unwrap_or(0));
        let transitions = trans
            .into_iter()
            .map(|(at, idx)| Transition {
                at,
                offset_s: types.get(idx).copied().unwrap_or(0),
            })
            .collect();
        Self {
            transitions,
            initial_offset_s: initial,
            source,
        }
    }

    /// Offset (s) para um instante (s desde a época).
    pub fn offset_at(&self, epoch_s: i64) -> i32 {
        let mut off = self.initial_offset_s;
        for t in &self.transitions {
            if epoch_s >= t.at {
                off = t.offset_s;
            } else {
                break;
            }
        }
        off
    }

    /// Hora local agora.
    pub fn now(&self) -> LocalTime {
        self.at(SystemTime::now())
    }

    /// Hora local num instante.
    pub fn at(&self, time: SystemTime) -> LocalTime {
        let epoch_s = time
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let local = epoch_s + self.offset_at(epoch_s) as i64;
        let days = local.div_euclid(86_400);
        let secs = local.rem_euclid(86_400);
        let (year, month, day, weekday) = civil_from_days(days);
        LocalTime {
            year,
            month,
            day,
            weekday,
            hour: (secs / 3600) as u32,
            minute: ((secs % 3600) / 60) as u32,
            second: (secs % 60) as u32,
        }
    }
}

fn read_transitions(
    bytes: &[u8],
    pos: &mut usize,
    count: u32,
    wide: bool,
) -> Result<Vec<(i64, usize)>, String> {
    let step = if wide { 8 } else { 4 };
    let mut times = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if *pos + step > bytes.len() {
            return Err("TZif truncado nas transições".to_string());
        }
        let at = if wide {
            i64::from_be_bytes(bytes[*pos..*pos + 8].try_into().unwrap())
        } else {
            i32::from_be_bytes(bytes[*pos..*pos + 4].try_into().unwrap()) as i64
        };
        times.push(at);
        *pos += step;
    }
    let mut out = Vec::with_capacity(count as usize);
    for at in times {
        if *pos + 1 > bytes.len() {
            return Err("TZif truncado nos índices de tipo".to_string());
        }
        out.push((at, bytes[*pos] as usize));
        *pos += 1;
    }
    Ok(out)
}

fn read_types(bytes: &[u8], pos: &mut usize, count: u32) -> Result<Vec<i32>, String> {
    let mut types = Vec::with_capacity(count as usize);
    for _ in 0..count {
        if *pos + 6 > bytes.len() {
            return Err("TZif truncado nos tipos".to_string());
        }
        types.push(i32::from_be_bytes(
            bytes[*pos..*pos + 4].try_into().unwrap(),
        ));
        *pos += 6; // gmtoff (4) + isdst (1) + abbrind (1)
    }
    Ok(types)
}

/// `$TZ`: caminho absoluto, `:caminho`, ou relativo a
/// `/usr/share/zoneinfo`. Regra POSIX (`EST5EDT,...`) não é
/// suportada aqui (retorna `None` → cai para /etc/localtime).
fn tz_path_from_env() -> Option<PathBuf> {
    let tz = std::env::var("TZ").ok().filter(|v| !v.trim().is_empty())?;
    let tz = tz.strip_prefix(':').unwrap_or(&tz);
    if tz.contains(',') || tz.is_empty() {
        return None;
    }
    let path = PathBuf::from(tz);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(PathBuf::from("/usr/share/zoneinfo").join(tz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates_match_known_days() {
        // 1970-01-01, quinta-feira (4).
        assert_eq!(civil_from_days(0), (1970, 1, 1, 4));
        // 2000-01-01, sábado (6). Dias: 10957.
        assert_eq!(civil_from_days(10_957), (2000, 1, 1, 6));
        // 2026-12-08, terça-feira (2). Conferido com `date`.
        assert_eq!(civil_from_days(20_795), (2026, 12, 8, 2));
        // 2024-02-29, ano bissexto, quinta-feira.
        assert_eq!(civil_from_days(19_782), (2024, 2, 29, 4));
    }

    #[test]
    fn sao_paulo_offset_is_minus_3() {
        let clock = Clock::from_file(Path::new("/usr/share/zoneinfo/America/Sao_Paulo"))
            .expect("zoneinfo de São Paulo existe neste host");
        // 2026-12-08 18:00 UTC = 2026-12-08 15:00 em SP (-03:00,
        // sem horário de verão desde 2019).
        let epoch = 1_796_752_800i64;
        let utc = UNIX_EPOCH + std::time::Duration::from_secs(epoch as u64);
        assert_eq!(clock.offset_at(epoch), -10_800);
        let local = clock.at(utc);
        assert_eq!((local.year, local.month, local.day), (2026, 12, 8));
        assert_eq!((local.hour, local.minute), (15, 0));
        assert_eq!(local.weekday, 2);
    }

    #[test]
    fn utc_clock_has_zero_offset() {
        let clock = Clock::utc();
        assert_eq!(clock.offset_at(1_796_200_400), 0);
        let t = clock.at(UNIX_EPOCH + std::time::Duration::from_secs(3_661));
        assert_eq!((t.hour, t.minute, t.second), (1, 1, 1));
    }

    #[test]
    fn invalid_tzif_is_an_error() {
        assert!(Clock::from_tzif_bytes(b"nada", "x".to_string()).is_err());
        assert!(Clock::from_tzif_bytes(b"TZif2", "x".to_string()).is_err());
    }

    #[test]
    fn format_pt_br() {
        let t = LocalTime {
            year: 2026,
            month: 12,
            day: 8,
            weekday: 2,
            hour: 18,
            minute: 42,
            second: 5,
        };
        assert_eq!(t.format_time(), "18:42");
        assert_eq!(t.format_date(), "ter, 08 dez");
        assert_eq!(t.format_datetime(), "ter, 08 dez 18:42");
        assert_eq!(t.format_panel(), "ter 8 dez  18:42");
    }

    #[test]
    fn system_clock_loads_on_this_host() {
        let clock = Clock::system();
        let now = clock.now();
        assert!(now.year >= 2026);
        assert!((1..=12).contains(&now.month));
        assert!((1..=31).contains(&now.day));
    }
}
