use crate::codegen::regions::CommentStyle;
use crate::codegen::types::{escape_cpp, escape_py_single, sanitize_symbol_name};
use crate::model::{Behavior, LogLevel, ThresholdOp, WaveformMode};
use std::collections::BTreeMap;

/// Start marker for a generated behavior block (regenerated on every Generate).
pub fn behavior_start_marker(style: CommentStyle, id: &str) -> String {
    format!("{} >>> rosforge:behavior {}", style.prefix(), id)
}

/// End marker for a generated behavior block.
pub fn behavior_end_marker(style: CommentStyle, id: &str) -> String {
    format!("{} <<< rosforge:behavior {}", style.prefix(), id)
}

/// Target publisher metadata needed by behaviors that publish to another port on the same node.
#[derive(Debug, Clone, Copy)]
pub struct PubTargetInfo<'a> {
    pub symbol: &'a str,
    pub py_type_name: &'a str,
    pub cpp_type_name: &'a str,
}

/// Validates a dot-separated ROS message field path such as `data`, `linear.x`, or `pose.position.x`.
pub fn is_valid_field_path(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    trimmed.split('.').all(|seg| {
        let mut chars = seg.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        (first.is_ascii_alphabetic() || first == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Strips optional leading `in.` or `msg.` prefix from a field reference.
pub fn normalize_input_field(path: &str) -> &str {
    let trimmed = path.trim();
    trimmed
        .strip_prefix("in.")
        .or_else(|| trimmed.strip_prefix("msg."))
        .unwrap_or(trimmed)
}

/// Strips optional leading `out.` or `response.` prefix from an output field path.
pub fn normalize_output_field(path: &str) -> &str {
    let trimmed = path.trim();
    trimmed
        .strip_prefix("out.")
        .or_else(|| trimmed.strip_prefix("response."))
        .unwrap_or(trimmed)
}

// ============================================================================
// Field Math Expression Parser, Validator & Emitter (SPEC F3.2, §6.1)
// Allowed: numeric literals, field refs (e.g. `data`, `linear.x`), `+ - * /`,
// unary `+ -`, parentheses, and functions `abs(x)`, `min(a,b)`, `max(a,b)`,
// `clamp(x, lo, hi)`.
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub enum MathExpr {
    Number(f64),
    Field(String),
    UnaryNeg(Box<MathExpr>),
    Binary {
        op: BinaryOp,
        lhs: Box<MathExpr>,
        rhs: Box<MathExpr>,
    },
    Call {
        func: MathFunc,
        args: Vec<MathExpr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathFunc {
    Abs,
    Min,
    Max,
    Clamp,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
}

fn tokenize_math(input: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            c if c.is_ascii_digit() || c == '.' => {
                let start = i;
                let mut seen_dot = c == '.';
                i += 1;
                while i < chars.len() {
                    let ch = chars[i];
                    if ch.is_ascii_digit() {
                        i += 1;
                    } else if ch == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else if (ch == 'e' || ch == 'E') && i + 1 < chars.len() {
                        i += 1;
                        if matches!(chars.get(i), Some('+' | '-')) {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                let slice: String = chars[start..i].iter().collect();
                let num = slice
                    .parse::<f64>()
                    .map_err(|_| format!("Invalid number literal '{slice}'"))?;
                if !num.is_finite() {
                    return Err(format!("Non-finite number literal '{slice}'"));
                }
                tokens.push(Token::Number(num));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                i += 1;
                while i < chars.len()
                    && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '.')
                {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                if !is_valid_field_path(&ident) {
                    return Err(format!("Invalid identifier or field path '{ident}'"));
                }
                tokens.push(Token::Ident(ident));
            }
            other => {
                return Err(format!("Unexpected character '{other}' in expression"));
            }
        }
    }

    Ok(tokens)
}

struct MathParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl MathParser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn parse_add(&mut self) -> Result<MathExpr, String> {
        let mut lhs = self.parse_mul()?;
        while let Some(tok) = self.peek() {
            let op = match tok {
                Token::Plus => BinaryOp::Add,
                Token::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.parse_mul()?;
            lhs = MathExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<MathExpr, String> {
        let mut lhs = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            let op = match tok {
                Token::Star => BinaryOp::Mul,
                Token::Slash => BinaryOp::Div,
                _ => break,
            };
            self.next();
            let rhs = self.parse_unary()?;
            lhs = MathExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<MathExpr, String> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.next();
                Ok(MathExpr::UnaryNeg(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<MathExpr, String> {
        match self.next() {
            Some(Token::Number(n)) => Ok(MathExpr::Number(n)),
            Some(Token::LParen) => {
                let expr = self.parse_add()?;
                match self.next() {
                    Some(Token::RParen) => Ok(expr),
                    _ => Err("Expected closing ')' in expression".to_string()),
                }
            }
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next(); // consume '('
                    let (func, expected_arity) = match name.as_str() {
                        "abs" => (MathFunc::Abs, 1),
                        "min" => (MathFunc::Min, 2),
                        "max" => (MathFunc::Max, 2),
                        "clamp" => (MathFunc::Clamp, 3),
                        other => {
                            return Err(format!(
                                "Unsupported function '{other}' (allowed: abs, min, max, clamp)"
                            ));
                        }
                    };
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_add()?);
                            match self.peek() {
                                Some(Token::Comma) => {
                                    self.next();
                                }
                                Some(Token::RParen) => break,
                                _ => {
                                    return Err(format!(
                                        "Expected ',' or ')' in call to '{name}'"
                                    ));
                                }
                            }
                        }
                    }
                    match self.next() {
                        Some(Token::RParen) => {}
                        _ => return Err(format!("Expected ')' after arguments to '{name}'")),
                    }
                    if args.len() != expected_arity {
                        return Err(format!(
                            "Function '{name}' expects {expected_arity} argument(s), got {}",
                            args.len()
                        ));
                    }
                    Ok(MathExpr::Call { func, args })
                } else {
                    let normalized = normalize_input_field(&name);
                    if !is_valid_field_path(normalized) {
                        return Err(format!("Invalid field reference '{name}'"));
                    }
                    Ok(MathExpr::Field(normalized.to_string()))
                }
            }
            Some(other) => Err(format!("Unexpected token {other:?} in expression")),
            None => Err("Unexpected end of expression".to_string()),
        }
    }
}

/// Parses and validates a restricted Field Math expression (`+ - * / abs min max clamp` + field refs).
pub fn parse_field_math_expr(input: &str) -> Result<MathExpr, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Expression cannot be empty".to_string());
    }
    let tokens = tokenize_math(trimmed)?;
    if tokens.is_empty() {
        return Err("Expression cannot be empty".to_string());
    }
    let mut parser = MathParser { tokens, pos: 0 };
    let expr = parser.parse_add()?;
    if parser.pos < parser.tokens.len() {
        return Err(format!(
            "Unexpected trailing token {:?} in expression",
            parser.tokens[parser.pos]
        ));
    }
    Ok(expr)
}

fn format_f64_literal(v: f64) -> String {
    let s = v.to_string();
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

/// Emits a validated `MathExpr` as a Python expression operating on `msg`.
pub fn emit_math_expr_python(expr: &MathExpr) -> String {
    match expr {
        MathExpr::Number(n) => format_f64_literal(*n),
        MathExpr::Field(path) => format!("float(msg.{path})"),
        MathExpr::UnaryNeg(inner) => format!("(-{})", emit_math_expr_python(inner)),
        MathExpr::Binary { op, lhs, rhs } => {
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
            };
            format!(
                "({} {} {})",
                emit_math_expr_python(lhs),
                op_str,
                emit_math_expr_python(rhs)
            )
        }
        MathExpr::Call { func, args } => match func {
            MathFunc::Abs => format!("abs({})", emit_math_expr_python(&args[0])),
            MathFunc::Min => format!(
                "min({}, {})",
                emit_math_expr_python(&args[0]),
                emit_math_expr_python(&args[1])
            ),
            MathFunc::Max => format!(
                "max({}, {})",
                emit_math_expr_python(&args[0]),
                emit_math_expr_python(&args[1])
            ),
            MathFunc::Clamp => format!(
                "max({}, min({}, {}))",
                emit_math_expr_python(&args[1]),
                emit_math_expr_python(&args[2]),
                emit_math_expr_python(&args[0])
            ),
        },
    }
}

/// Emits a validated `MathExpr` as a C++17 `double` expression operating on `msg` (`SharedPtr`).
pub fn emit_math_expr_cpp(expr: &MathExpr) -> String {
    match expr {
        MathExpr::Number(n) => format_f64_literal(*n),
        MathExpr::Field(path) => format!("static_cast<double>(msg->{path})"),
        MathExpr::UnaryNeg(inner) => format!("(-{})", emit_math_expr_cpp(inner)),
        MathExpr::Binary { op, lhs, rhs } => {
            let op_str = match op {
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
            };
            format!(
                "({} {} {})",
                emit_math_expr_cpp(lhs),
                op_str,
                emit_math_expr_cpp(rhs)
            )
        }
        MathExpr::Call { func, args } => match func {
            MathFunc::Abs => format!("std::abs({})", emit_math_expr_cpp(&args[0])),
            MathFunc::Min => format!(
                "std::min({}, {})",
                emit_math_expr_cpp(&args[0]),
                emit_math_expr_cpp(&args[1])
            ),
            MathFunc::Max => format!(
                "std::max({}, {})",
                emit_math_expr_cpp(&args[0]),
                emit_math_expr_cpp(&args[1])
            ),
            MathFunc::Clamp => format!(
                "std::clamp({}, {}, {})",
                emit_math_expr_cpp(&args[0]),
                emit_math_expr_cpp(&args[1]),
                emit_math_expr_cpp(&args[2])
            ),
        },
    }
}

// ============================================================================
// Constant field assignment helpers (PublishConstant & EchoService)
// ============================================================================

enum ParsedConstValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

fn parse_const_value(raw: &str) -> ParsedConstValue {
    let trimmed = raw.trim();
    // Explicit quotes force string value even if contents look numeric/boolean.
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return ParsedConstValue::Str(trimmed[1..trimmed.len() - 1].to_string());
    }
    if trimmed.eq_ignore_ascii_case("true") {
        return ParsedConstValue::Bool(true);
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return ParsedConstValue::Bool(false);
    }
    if let Ok(i) = trimmed.parse::<i64>() {
        return ParsedConstValue::Int(i);
    }
    if let Ok(f) = trimmed.parse::<f64>() {
        if f.is_finite() {
            return ParsedConstValue::Float(f);
        }
    }
    ParsedConstValue::Str(raw.to_string())
}

fn emit_python_field_assign(target_expr: &str, field_path: &str, raw_val: &str) -> String {
    let lhs = format!("{target_expr}.{field_path}");
    match parse_const_value(raw_val) {
        ParsedConstValue::Bool(b) => {
            format!("{lhs} = {}", if b { "True" } else { "False" })
        }
        ParsedConstValue::Int(i) => format!("{lhs} = type({lhs})({i})"),
        ParsedConstValue::Float(f) => {
            format!("{lhs} = type({lhs})({})", format_f64_literal(f))
        }
        ParsedConstValue::Str(s) => format!("{lhs} = '{}'", escape_py_single(&s)),
    }
}

fn emit_cpp_field_assign(target_expr: &str, sep: &str, field_path: &str, raw_val: &str) -> String {
    let lhs = format!("{target_expr}{sep}{field_path}");
    match parse_const_value(raw_val) {
        ParsedConstValue::Bool(b) => {
            format!("{lhs} = {};", if b { "true" } else { "false" })
        }
        ParsedConstValue::Int(i) => format!("{lhs} = static_cast<decltype({lhs})>({i});"),
        ParsedConstValue::Float(f) => format!(
            "{lhs} = static_cast<decltype({lhs})>({});",
            format_f64_literal(f)
        ),
        ParsedConstValue::Str(s) => format!("{lhs} = std::string(\"{}\");", escape_cpp(&s)),
    }
}

fn threshold_op_str(op: ThresholdOp) -> &'static str {
    match op {
        ThresholdOp::Gt => ">",
        ThresholdOp::Gte => ">=",
        ThresholdOp::Lt => "<",
        ThresholdOp::Lte => "<=",
        ThresholdOp::Eq => "==",
        ThresholdOp::Neq => "!=",
    }
}

/// Stable identifier suffix derived from an entity id (port/timer) for state member names.
pub fn state_suffix(entity_id: &str) -> String {
    sanitize_symbol_name(entity_id)
}

// ============================================================================
// Python behavior code emitter
// ============================================================================

#[derive(Debug, Default)]
pub struct PythonBehaviorNeeds {
    pub needs_math: bool,
    pub needs_time: bool,
    pub init_lines: Vec<String>,
}

pub fn collect_python_behavior_needs(
    entity_id: &str,
    behavior: &Behavior,
    needs: &mut PythonBehaviorNeeds,
) {
    let suf = state_suffix(entity_id);
    match behavior {
        Behavior::Republish {
            throttle_hz: Some(_),
            ..
        } => {
            needs.needs_time = true;
            needs
                .init_lines
                .push(format!("        self._last_republish_{suf} = 0.0"));
        }
        Behavior::Waveform { mode, .. } => match mode {
            WaveformMode::Counter | WaveformMode::Ramp => {
                needs
                    .init_lines
                    .push(format!("        self._wf_val_{suf} = 0.0"));
            }
            WaveformMode::Sine => {
                needs.needs_math = true;
                needs.needs_time = true;
                needs
                    .init_lines
                    .push(format!("        self._wf_t0_{suf} = time.monotonic()"));
            }
        },
        Behavior::FakeAction { .. } => {
            needs.needs_time = true;
        }
        _ => {}
    }
}

/// Emits the Python body lines (8-space indented) for a behavior on a port or timer.
/// Returns `None` if a required target publisher is missing or expression is invalid.
pub fn emit_python_behavior_body(
    entity_id: &str,
    behavior: &Behavior,
    channel_name: Option<&str>,
    channel_interface: Option<&str>,
    target_pub: Option<PubTargetInfo<'_>>,
) -> Vec<String> {
    let suf = state_suffix(entity_id);
    let mut lines = Vec::new();

    match behavior {
        Behavior::LogMessage { level, fields } => {
            let log_fn = match level {
                LogLevel::Debug => "debug",
                LogLevel::Info => "info",
                LogLevel::Warn => "warning",
                LogLevel::Error => "error",
            };
            let topic = escape_py_single(channel_name.unwrap_or(""));
            if fields.is_empty() {
                lines.push(format!(
                    "        self.get_logger().{log_fn}(f'[{topic}] {{msg}}')"
                ));
            } else {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|f| {
                        let norm = normalize_input_field(f);
                        format!("{norm}={{msg.{norm}}}")
                    })
                    .collect();
                lines.push(format!(
                    "        self.get_logger().{log_fn}(f'[{topic}] {}')",
                    parts.join(", ")
                ));
            }
        }

        Behavior::Republish { throttle_hz, .. } => {
            if let Some(pub_info) = target_pub {
                if let Some(hz) = throttle_hz {
                    let hz_lit = format_f64_literal(*hz);
                    lines.push("        _now = time.monotonic()".to_string());
                    lines.push(format!(
                        "        if (_now - self._last_republish_{suf}) >= (1.0 / {hz_lit}):"
                    ));
                    lines.push(format!("            self._last_republish_{suf} = _now"));
                    lines.push(format!("            self.{}.publish(msg)", pub_info.symbol));
                } else {
                    lines.push(format!("        self.{}.publish(msg)", pub_info.symbol));
                }
            }
        }

        Behavior::PublishConstant { fields, .. } => {
            if let Some(pub_info) = target_pub {
                lines.push(format!("        msg = {}()", pub_info.py_type_name));
                for (field, val) in fields {
                    let norm = normalize_output_field(field);
                    lines.push(format!(
                        "        {}",
                        emit_python_field_assign("msg", norm, val)
                    ));
                }
                lines.push(format!("        self.{}.publish(msg)", pub_info.symbol));
            }
        }

        Behavior::Waveform {
            field,
            mode,
            amplitude,
            frequency_hz,
            step,
            ..
        } => {
            if let Some(pub_info) = target_pub {
                let norm = normalize_output_field(field);
                lines.push(format!("        msg = {}()", pub_info.py_type_name));
                match mode {
                    WaveformMode::Counter => {
                        lines.push(format!("        _val = self._wf_val_{suf}"));
                        lines.push(format!(
                            "        self._wf_val_{suf} += {}",
                            format_f64_literal(*step)
                        ));
                    }
                    WaveformMode::Sine => {
                        lines.push(format!(
                            "        _t = time.monotonic() - self._wf_t0_{suf}"
                        ));
                        lines.push(format!(
                            "        _val = {} * math.sin(2.0 * math.pi * {} * _t)",
                            format_f64_literal(*amplitude),
                            format_f64_literal(*frequency_hz)
                        ));
                    }
                    WaveformMode::Ramp => {
                        let amp_lit = format_f64_literal(*amplitude);
                        let step_lit = format_f64_literal(*step);
                        lines.push(format!("        _val = self._wf_val_{suf}"));
                        lines.push(format!(
                            "        self._wf_val_{suf} = (self._wf_val_{suf} + {step_lit}) % {amp_lit} if {amp_lit} > 0.0 else self._wf_val_{suf} + {step_lit}"
                        ));
                    }
                }
                lines.push(format!(
                    "        msg.{norm} = type(msg.{norm})(_val)"
                ));
                lines.push(format!("        self.{}.publish(msg)", pub_info.symbol));
            }
        }

        Behavior::FieldMath {
            output_field,
            expression,
            ..
        } => {
            if let (Some(pub_info), Ok(expr)) = (target_pub, parse_field_math_expr(expression)) {
                let norm = normalize_output_field(output_field);
                let py_expr = emit_math_expr_python(&expr);
                lines.push(format!("        out_msg = {}()", pub_info.py_type_name));
                lines.push(format!("        _val = {py_expr}"));
                lines.push(format!(
                    "        out_msg.{norm} = type(out_msg.{norm})(_val)"
                ));
                lines.push(format!("        self.{}.publish(out_msg)", pub_info.symbol));
            }
        }

        Behavior::Threshold {
            input_field,
            operator,
            value,
            ..
        } => {
            if let Some(pub_info) = target_pub {
                let norm = normalize_input_field(input_field);
                let op = threshold_op_str(*operator);
                let val_lit = format_f64_literal(*value);
                lines.push(format!("        out_msg = {}()", pub_info.py_type_name));
                lines.push(format!(
                    "        out_msg.data = bool(float(msg.{norm}) {op} {val_lit})"
                ));
                lines.push(format!("        self.{}.publish(out_msg)", pub_info.symbol));
            }
        }

        Behavior::EchoService { fields } => {
            let iface = channel_interface.unwrap_or("");
            if fields.is_empty()
                && (iface == "std_srvs/srv/Trigger" || iface == "std_srvs/srv/SetBool")
            {
                lines.push("        response.success = True".to_string());
                lines.push("        response.message = 'OK'".to_string());
            } else {
                for (field, val) in fields {
                    let norm = normalize_output_field(field);
                    lines.push(format!(
                        "        {}",
                        emit_python_field_assign("response", norm, val)
                    ));
                }
            }
        }

        Behavior::FakeAction {
            steps,
            step_delay_ms,
        } => {
            let total_steps = (*steps).max(1);
            let delay_sec = format_f64_literal((*step_delay_ms as f64) / 1000.0);
            let action_type = channel_interface
                .and_then(|s| s.rsplit('/').next())
                .unwrap_or("Action");
            lines.push(format!("        for _step in range({total_steps}):"));
            lines.push("            if goal_handle.is_cancel_requested:".to_string());
            lines.push("                goal_handle.canceled()".to_string());
            lines.push("                return result".to_string());
            lines.push(format!("            feedback = {action_type}.Feedback()"));
            lines.push(format!(
                "            _progress = float(_step + 1) / float({total_steps})"
            ));
            lines.push("            if hasattr(feedback, 'progress'):".to_string());
            lines.push(
                "                feedback.progress = type(feedback.progress)(_progress)"
                    .to_string(),
            );
            lines.push("            elif hasattr(feedback, 'percent_complete'):".to_string());
            lines.push(
                "                feedback.percent_complete = type(feedback.percent_complete)(_progress * 100.0)"
                    .to_string(),
            );
            lines.push("            goal_handle.publish_feedback(feedback)".to_string());
            if *step_delay_ms > 0 {
                lines.push(format!("            time.sleep({delay_sec})"));
            }
            lines.push("        goal_handle.succeed()".to_string());
        }
    }

    lines
}

// ============================================================================
// C++ behavior code emitter (-Wall -Wextra -Wpedantic clean under ROS 2 Jazzy)
// ============================================================================

#[derive(Debug, Default)]
pub struct CppBehaviorNeeds {
    pub needs_algorithm: bool,
    pub needs_cmath: bool,
    pub needs_sstream: bool,
    pub needs_type_traits: bool,
    pub needs_fake_action_helper: bool,
    pub member_decls: Vec<String>,
}

pub fn collect_cpp_behavior_needs(
    entity_id: &str,
    behavior: &Behavior,
    needs: &mut CppBehaviorNeeds,
) {
    let suf = state_suffix(entity_id);
    match behavior {
        Behavior::LogMessage { fields, .. } => {
            if !fields.is_empty() {
                needs.needs_sstream = true;
            }
        }
        Behavior::Republish {
            throttle_hz: Some(_),
            ..
        } => {
            needs
                .member_decls
                .push(format!("  bool has_last_republish_{suf}_ = false;"));
            needs.member_decls.push(format!(
                "  std::chrono::steady_clock::time_point last_republish_{suf}_{{}};"
            ));
        }
        Behavior::Waveform { mode, .. } => match mode {
            WaveformMode::Counter => {
                needs
                    .member_decls
                    .push(format!("  double wf_val_{suf}_ = 0.0;"));
            }
            WaveformMode::Sine => {
                needs.needs_cmath = true;
                needs.member_decls.push(format!(
                    "  std::chrono::steady_clock::time_point wf_t0_{suf}_{{std::chrono::steady_clock::now()}};"
                ));
            }
            WaveformMode::Ramp => {
                needs.needs_cmath = true;
                needs
                    .member_decls
                    .push(format!("  double wf_val_{suf}_ = 0.0;"));
            }
        },
        Behavior::FieldMath { .. } => {
            needs.needs_algorithm = true;
            needs.needs_cmath = true;
        }
        Behavior::FakeAction { .. } => {
            needs.needs_type_traits = true;
            needs.needs_fake_action_helper = true;
        }
        _ => {}
    }
}

/// Optional SFINAE helper emitted once per C++ node file that uses `FakeAction`.
pub const CPP_FAKE_ACTION_HELPER: &str = r#"namespace rosforge_detail {
template <typename T, typename = void>
struct HasProgressField : std::false_type {};

template <typename T>
struct HasProgressField<T, std::void_t<decltype(std::declval<T &>().progress = 0.0)>>
  : std::true_type {};

template <typename T, typename = void>
struct HasPercentCompleteField : std::false_type {};

template <typename T>
struct HasPercentCompleteField<
  T,
  std::void_t<decltype(std::declval<T &>().percent_complete = 0.0)>>
  : std::true_type {};

template <typename T>
inline void set_progress_if_present(T & feedback, double progress) {
  if constexpr (HasProgressField<T>::value) {
    feedback.progress = static_cast<decltype(feedback.progress)>(progress);
  } else if constexpr (HasPercentCompleteField<T>::value) {
    feedback.percent_complete =
      static_cast<decltype(feedback.percent_complete)>(progress * 100.0);
  } else {
    (void)feedback;
    (void)progress;
  }
}
}  // namespace rosforge_detail
"#;

/// Emits the C++ body lines (4-space indented) for a behavior on a port or timer.
pub fn emit_cpp_behavior_body(
    entity_id: &str,
    behavior: &Behavior,
    channel_name: Option<&str>,
    channel_interface: Option<&str>,
    cpp_channel_type: Option<&str>,
    target_pub: Option<PubTargetInfo<'_>>,
) -> Vec<String> {
    let suf = state_suffix(entity_id);
    let mut lines = Vec::new();

    match behavior {
        Behavior::LogMessage { level, fields } => {
            let macro_name = match level {
                LogLevel::Debug => "RCLCPP_DEBUG",
                LogLevel::Info => "RCLCPP_INFO",
                LogLevel::Warn => "RCLCPP_WARN",
                LogLevel::Error => "RCLCPP_ERROR",
            };
            let topic = escape_cpp(channel_name.unwrap_or(""));
            if fields.is_empty() {
                lines.push(format!(
                    "    {macro_name}(this->get_logger(), \"[{topic}] %s\", to_yaml(*msg).c_str());"
                ));
            } else {
                lines.push("    std::ostringstream oss;".to_string());
                lines.push("    oss << std::boolalpha;".to_string());
                for (idx, field) in fields.iter().enumerate() {
                    let norm = normalize_input_field(field);
                    let sep = if idx == 0 { "" } else { ", " };
                    lines.push(format!(
                        "    oss << \"{sep}{norm}=\" << msg->{norm};"
                    ));
                }
                lines.push(format!(
                    "    {macro_name}(this->get_logger(), \"[{topic}] %s\", oss.str().c_str());"
                ));
            }
        }

        Behavior::Republish { throttle_hz, .. } => {
            if let Some(pub_info) = target_pub {
                if let Some(hz) = throttle_hz {
                    let hz_lit = format_f64_literal(*hz);
                    lines.push("    const auto now = std::chrono::steady_clock::now();".to_string());
                    lines.push(format!(
                        "    if (!has_last_republish_{suf}_ || std::chrono::duration<double>(now - last_republish_{suf}_).count() >= (1.0 / {hz_lit})) {{"
                    ));
                    lines.push(format!("      has_last_republish_{suf}_ = true;"));
                    lines.push(format!("      last_republish_{suf}_ = now;"));
                    lines.push(format!("      {}_->publish(*msg);", pub_info.symbol));
                    lines.push("    }".to_string());
                } else {
                    lines.push(format!("    {}_->publish(*msg);", pub_info.symbol));
                }
            }
        }

        Behavior::PublishConstant { fields, .. } => {
            if let Some(pub_info) = target_pub {
                lines.push(format!("    {} msg{{}};", pub_info.cpp_type_name));
                for (field, val) in fields {
                    let norm = normalize_output_field(field);
                    lines.push(format!(
                        "    {}",
                        emit_cpp_field_assign("msg", ".", norm, val)
                    ));
                }
                lines.push(format!("    {}_->publish(msg);", pub_info.symbol));
            }
        }

        Behavior::Waveform {
            field,
            mode,
            amplitude,
            frequency_hz,
            step,
            ..
        } => {
            if let Some(pub_info) = target_pub {
                let norm = normalize_output_field(field);
                lines.push(format!("    {} msg{{}};", pub_info.cpp_type_name));
                match mode {
                    WaveformMode::Counter => {
                        lines.push(format!("    const double val = wf_val_{suf}_;"));
                        lines.push(format!(
                            "    wf_val_{suf}_ += {};",
                            format_f64_literal(*step)
                        ));
                    }
                    WaveformMode::Sine => {
                        lines.push(format!(
                            "    const double elapsed = std::chrono::duration<double>(std::chrono::steady_clock::now() - wf_t0_{suf}_).count();"
                        ));
                        lines.push(format!(
                            "    const double val = {} * std::sin(2.0 * 3.14159265358979323846 * {} * elapsed);",
                            format_f64_literal(*amplitude),
                            format_f64_literal(*frequency_hz)
                        ));
                    }
                    WaveformMode::Ramp => {
                        let amp_lit = format_f64_literal(*amplitude);
                        let step_lit = format_f64_literal(*step);
                        lines.push(format!("    const double val = wf_val_{suf}_;"));
                        lines.push(format!(
                            "    wf_val_{suf}_ = ({amp_lit} > 0.0) ? std::fmod(wf_val_{suf}_ + {step_lit}, {amp_lit}) : (wf_val_{suf}_ + {step_lit});"
                        ));
                    }
                }
                lines.push(format!(
                    "    msg.{norm} = static_cast<decltype(msg.{norm})>(val);"
                ));
                lines.push(format!("    {}_->publish(msg);", pub_info.symbol));
            }
        }

        Behavior::FieldMath {
            output_field,
            expression,
            ..
        } => {
            if let (Some(pub_info), Ok(expr)) = (target_pub, parse_field_math_expr(expression)) {
                let norm = normalize_output_field(output_field);
                let cpp_expr = emit_math_expr_cpp(&expr);
                lines.push(format!("    {} out_msg{{}};", pub_info.cpp_type_name));
                lines.push(format!("    const double val = {cpp_expr};"));
                lines.push(format!(
                    "    out_msg.{norm} = static_cast<decltype(out_msg.{norm})>(val);"
                ));
                lines.push(format!("    {}_->publish(out_msg);", pub_info.symbol));
            }
        }

        Behavior::Threshold {
            input_field,
            operator,
            value,
            ..
        } => {
            if let Some(pub_info) = target_pub {
                let norm = normalize_input_field(input_field);
                let op = threshold_op_str(*operator);
                let val_lit = format_f64_literal(*value);
                lines.push(format!("    {} out_msg{{}};", pub_info.cpp_type_name));
                lines.push(format!(
                    "    out_msg.data = (static_cast<double>(msg->{norm}) {op} {val_lit});"
                ));
                lines.push(format!("    {}_->publish(out_msg);", pub_info.symbol));
            }
        }

        Behavior::EchoService { fields } => {
            let iface = channel_interface.unwrap_or("");
            if fields.is_empty()
                && (iface == "std_srvs/srv/Trigger" || iface == "std_srvs/srv/SetBool")
            {
                lines.push("    response->success = true;".to_string());
                lines.push("    response->message = std::string(\"OK\");".to_string());
            } else {
                for (field, val) in fields {
                    let norm = normalize_output_field(field);
                    lines.push(format!(
                        "    {}",
                        emit_cpp_field_assign("response", "->", norm, val)
                    ));
                }
            }
        }

        Behavior::FakeAction {
            steps,
            step_delay_ms,
        } => {
            let total_steps = (*steps).max(1);
            let act_cpp = cpp_channel_type.unwrap_or("Action");
            lines.push(format!(
                "    for (std::uint32_t step = 0; step < {total_steps}U; ++step) {{"
            ));
            lines.push("      if (goal_handle->is_canceling()) {".to_string());
            lines.push("        goal_handle->canceled(result);".to_string());
            lines.push("        return;".to_string());
            lines.push("      }".to_string());
            lines.push(format!(
                "      auto feedback = std::make_shared<{act_cpp}::Feedback>();"
            ));
            lines.push(format!(
                "      const double progress = static_cast<double>(step + 1U) / static_cast<double>({total_steps}U);"
            ));
            lines.push("      rosforge_detail::set_progress_if_present(*feedback, progress);".to_string());
            lines.push("      goal_handle->publish_feedback(feedback);".to_string());
            if *step_delay_ms > 0 {
                lines.push(format!(
                    "      std::this_thread::sleep_for(std::chrono::milliseconds({step_delay_ms}));"
                ));
            }
            lines.push("    }".to_string());
            lines.push("    goal_handle->succeed(result);".to_string());
        }
    }

    lines
}

/// Convenience helper for validating constant field maps (PublishConstant / EchoService).
pub fn invalid_field_keys(fields: &BTreeMap<String, String>) -> Vec<String> {
    fields
        .keys()
        .filter(|k| !is_valid_field_path(normalize_output_field(k)))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_emits_field_math_expressions() {
        let expr = parse_field_math_expr("clamp(abs(linear.x) * 2.5 - 1, 0, max(angular.z, 10))")
            .expect("valid expression");
        let py = emit_math_expr_python(&expr);
        let cpp = emit_math_expr_cpp(&expr);

        assert_eq!(
            py,
            "max(0.0, min(max(float(msg.angular.z), 10.0), ((abs(float(msg.linear.x)) * 2.5) - 1.0)))"
        );
        assert_eq!(
            cpp,
            "std::clamp(((std::abs(static_cast<double>(msg->linear.x)) * 2.5) - 1.0), 0.0, std::max(static_cast<double>(msg->angular.z), 10.0))"
        );
    }

    #[test]
    fn normalizes_in_and_msg_prefixes_in_field_math() {
        let expr = parse_field_math_expr("-in.data / 2 + min(msg.x, 5)").expect("valid");
        assert_eq!(
            emit_math_expr_python(&expr),
            "(((-float(msg.data)) / 2.0) + min(float(msg.x), 5.0))"
        );
        assert_eq!(
            emit_math_expr_cpp(&expr),
            "(((-static_cast<double>(msg->data)) / 2.0) + std::min(static_cast<double>(msg->x), 5.0))"
        );
    }

    #[test]
    fn rejects_invalid_field_math_expressions() {
        assert!(parse_field_math_expr("").is_err());
        assert!(parse_field_math_expr("system('rm -rf /')").is_err());
        assert!(parse_field_math_expr("sin(data)").is_err());
        assert!(parse_field_math_expr("abs(1, 2)").is_err());
        assert!(parse_field_math_expr("clamp(data, 0)").is_err());
        assert!(parse_field_math_expr("data + * 2").is_err());
        assert!(parse_field_math_expr("(data + 1").is_err());
        assert!(parse_field_math_expr("data + 1)").is_err());
        assert!(parse_field_math_expr("foo..bar").is_err());
    }
}
