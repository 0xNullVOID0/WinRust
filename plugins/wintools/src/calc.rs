use crate::gui::*;
use std::cell::Cell;
use winrust_common::t;

/// + - * / ^ % ( ) sqrt(), decimal point or comma. None = bad expression or no finite result.
pub fn eval(s: &str) -> Option<f64> {
    let s: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        ',' => '.',
        '×' => '*',
        '÷' => '/',
        '−' => '-',
        c => c,
    }).collect();
    if s.len() > 1000 {
        return None; // also bounds the recursion below
    }
    let mut p = Parser { s, i: 0, depth: 0 };
    let v = p.sum()?;
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

struct Parser {
    s: Vec<char>,
    i: usize,
    depth: u32,
}

impl Parser {
    fn eat(&mut self, c: char) -> bool {
        let hit = self.s.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat('+') {
                v += self.product()?;
            } else if self.eat('-') {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            if self.eat('*') {
                v *= self.unary()?;
            } else if self.eat('/') {
                v /= self.unary()?;
            } else {
                return Some(v);
            }
        }
    }
    fn unary(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 100 {
            return None; // a pasted wall of brackets must not overflow the stack
        }
        let v = if self.eat('-') { -self.unary()? } else if self.eat('+') { self.unary()? } else { self.power()? };
        self.depth -= 1;
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while self.eat('%') {
            v /= 100.0;
        }
        if self.eat('^') {
            v = v.powf(self.unary()?);
        }
        Some(v)
    }
    fn atom(&mut self) -> Option<f64> {
        if self.s[self.i..].starts_with(&['s', 'q', 'r', 't']) {
            self.i += 4;
            return Some(self.unary()?.sqrt());
        }
        if self.eat('√') {
            return Some(self.unary()?.sqrt());
        }
        if self.eat('(') {
            let v = self.sum()?;
            return self.eat(')').then_some(v);
        }
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == '.') {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect::<String>().parse().ok()
    }
}

/// What may stand in the field: digits, operators and the word the sqrt button writes.
pub fn clean(s: &str) -> String {
    let keep = |p: &str| p.chars().filter(|c| c.is_ascii_digit() || " .,+-*/^%()√×÷−".contains(*c)).collect::<String>();
    s.split("sqrt").map(keep).collect::<Vec<_>>().join("sqrt")
}

/// 15 significant digits, so 0.1+0.2 reads as 0.3. The output parses back with `eval`.
pub fn show(v: f64) -> String {
    let r: f64 = format!("{v:.14e}").parse().unwrap_or(v);
    if r != 0.0 && !(1e-9..1e15).contains(&r.abs()) {
        let s = format!("{r:e}");
        let (m, e) = s.split_once('e').unwrap();
        format!("({m}*10^{e})")
    } else {
        format!("{}", r + 0.0)
    }
}

const KEYS: [[&str; 4]; 6] = [["(", ")", "%", "C"], ["sqrt", "^", "⌫", "/"], ["7", "8", "9", "*"], ["4", "5", "6", "-"], ["1", "2", "3", "+"], ["±", "0", ".", "="]];

thread_local!(static FIELD: Cell<isize> = const { Cell::new(0) });

fn field() -> HWND {
    FIELD.get() as HWND
}

fn put(s: &str) {
    set_text(field(), s);
    let n = s.encode_utf16().count();
    send(field(), EM_SETSEL, n, n as isize);
}

fn equals(h: HWND) {
    let s = text(field());
    if s.is_empty() {
        return;
    }
    match eval(&s) {
        Some(v) => put(&show(v)),
        None => info(h, t!("Не получается посчитать", "Cannot calculate that")),
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let e = ctl(h, "EDIT", "", WS_TABSTOP | (ES_RIGHT | ES_AUTOHSCROLL) as u32, WS_EX_CLIENTEDGE, 1);
            send(e, WM_SETFONT, font("Segoe UI", 18) as usize, 1);
            FIELD.set(e as isize);
            for (i, k) in KEYS.iter().flatten().enumerate() {
                ctl(h, "BUTTON", k, WS_TABSTOP, 0, 100 + i);
            }
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            let (gap, top) = (px(4), px(60));
            place(field(), gap, gap, cx - 2 * gap, top - 2 * gap);
            let (w, hh) = ((cx - gap) / 4, (cy - top - gap) / 6);
            for i in 0..24 {
                let b = unsafe { GetDlgItem(h, 100 + i) };
                place(b, gap + (i % 4) * w, top + (i / 4) * hh, w - gap, hh - gap);
            }
        }
        WM_SETFOCUS => {
            unsafe { SetFocus(field()) };
        }
        WM_COMMAND => {
            let id = wp & 0xffff;
            if id == 1 && (wp >> 16) as u32 == EN_CHANGE {
                // typed or pasted letters vanish, the caret stays where it was
                let s = text(field());
                let good = clean(&s);
                if good != s {
                    let mut end = 0u32;
                    send(field(), EM_GETSEL, 0, &mut end as *mut u32 as isize);
                    let at = (end as usize).saturating_sub(s.encode_utf16().count() - good.encode_utf16().count());
                    set_text(field(), &good);
                    send(field(), EM_SETSEL, at, at as isize);
                }
            } else if id == 2 {
                equals(h);
            } else if id == 3 {
                put("");
            } else if id >= 100 && (wp >> 16) as u32 == BN_CLICKED {
                let s = text(field());
                match KEYS.as_flattened()[id - 100] {
                    "C" => put(""),
                    "=" => equals(h),
                    "⌫" => put(&s.chars().take(s.chars().count().saturating_sub(1)).collect::<String>()),
                    "±" => put(&s.strip_prefix("-(").and_then(|r| r.strip_suffix(')')).map_or_else(|| format!("-({s})"), str::to_string)),
                    "sqrt" => put(&format!("{s}sqrt(")),
                    k => put(&format!("{s}{k}")),
                }
                unsafe { SetFocus(field()) };
                let n = text(field()).encode_utf16().count();
                send(field(), EM_SETSEL, n, n as isize);
            }
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run() {
    let h = window("wintools-calc", t!("Калькулятор", "Calculator"), 320, 440, proc, MAIN, 0);
    crate::gui::run(h, &[(false, VK_RETURN, 2), (false, VK_ESCAPE, 3)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_dropped() {
        assert_eq!(clean("2+аб3qx*(4,5)"), "2+3*(4,5)");
        assert_eq!(clean("sqrt(9)s"), "sqrt(9)");
    }

    #[test]
    fn evaluates_with_precedence() {
        for (s, v) in [("1+2*3", "7"), ("0,1+0,2", "0.3"), ("-2^2", "-4"), ("2^3^2", "512"), ("sqrt(16)/2", "2"), ("50%*200", "100"), ("(1+2)×3", "9")] {
            assert_eq!(eval(s).map(show).as_deref(), Some(v), "{s}");
        }
        for s in ["", "1/0", "1+", "(1", "abc", &"(".repeat(10_000), &"√".repeat(999)] {
            assert_eq!(eval(s), None);
        }
        let big = eval("2^70").unwrap();
        assert!((eval(&show(big)).unwrap() / big - 1.0).abs() < 1e-9);
    }
}
