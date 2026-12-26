use artex_core::error::{AppError, AppResult};

/// Compiled parameterized SQL WHERE fragment produced from an asset query DSL expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledDsl {
    pub sql: String,
    pub params: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    And,
    Or,
    Not,
    LParen,
    RParen,
    Term {
        field: String,
        op: Op,
        value: String,
    },
    FreeText(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Eq,
    NotEq,
    Like,
}

const ALLOWED_FIELDS: &[&str] = &[
    "type",
    "domain",
    "root_domain",
    "ip",
    "url",
    "page_title",
    "title",
    "service_name",
    "service_type",
    "method",
    "status_code",
    "status",
    "icp",
    "app_name",
    "bundle_id",
    "category",
    "tech",
    "technologies",
];

/// Parses an asset search DSL (e.g. `type=service AND (domain~api OR status=200)`)
/// into a safe, injection-proof parameterized SQL predicate.
pub fn compile_asset_dsl(input: &str, start_param_idx: usize) -> AppResult<CompiledDsl> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(CompiledDsl {
            sql: "TRUE".into(),
            params: Vec::new(),
        });
    }
    let tokens = tokenize(trimmed)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        params: Vec::new(),
        next_idx: start_param_idx,
    };
    let sql = parser.parse_or()?;
    if parser.pos != parser.tokens.len() {
        return Err(AppError::BadRequest(format!(
            "unexpected token in DSL near position {}",
            parser.pos
        )));
    }
    Ok(CompiledDsl {
        sql,
        params: parser.params,
    })
}

fn tokenize(input: &str) -> AppResult<Vec<Token>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            c if c.is_whitespace() => i += 1,
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            _ => {
                let start = i;
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && chars[i] != '('
                    && chars[i] != ')'
                {
                    if chars[i] == '"' || chars[i] == '\'' {
                        let q = chars[i];
                        i += 1;
                        while i < chars.len() && chars[i] != q {
                            if chars[i] == '\\' && i + 1 < chars.len() {
                                i += 2;
                            } else {
                                i += 1;
                            }
                        }
                        if i >= chars.len() {
                            return Err(AppError::BadRequest("unterminated quote in DSL".into()));
                        }
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
                let raw: String = chars[start..i].iter().collect();
                match raw.to_ascii_uppercase().as_str() {
                    "AND" | "&&" => tokens.push(Token::And),
                    "OR" | "||" => tokens.push(Token::Or),
                    "NOT" | "!" => tokens.push(Token::Not),
                    _ => {
                        if let Some(tok) = parse_term(&raw)? {
                            tokens.push(tok);
                        } else {
                            tokens.push(Token::FreeText(unquote(&raw)));
                        }
                    }
                }
            }
        }
    }
    Ok(tokens)
}

fn parse_term(raw: &str) -> AppResult<Option<Token>> {
    for (sep, op) in [("!=", Op::NotEq), ("==", Op::Eq), ("=", Op::Eq), ("~", Op::Like), (":", Op::Like)] {
        if let Some(idx) = raw.find(sep) {
            let field = raw[..idx].trim().to_ascii_lowercase();
            let value = unquote(raw[idx + sep.len()..].trim());
            if ALLOWED_FIELDS.contains(&field.as_str()) {
                return Ok(Some(Token::Term { field, op, value }));
            }
            return Err(AppError::BadRequest(format!("unsupported DSL field '{field}'")));
        }
    }
    Ok(None)
}

fn unquote(s: &str) -> String {
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    params: Vec<String>,
    next_idx: usize,
}

impl Parser {
    fn push_param(&mut self, val: String) -> String {
        let idx = self.next_idx;
        self.next_idx += 1;
        self.params.push(val);
        format!("${idx}")
    }

    fn parse_or(&mut self) -> AppResult<String> {
        let mut left = self.parse_and()?;
        while matches!(self.tokens.get(self.pos), Some(Token::Or)) {
            self.pos += 1;
            let right = self.parse_and()?;
            left = format!("({left} OR {right})");
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> AppResult<String> {
        let mut left = self.parse_not()?;
        while matches!(self.tokens.get(self.pos), Some(Token::And)) {
            self.pos += 1;
            let right = self.parse_not()?;
            left = format!("({left} AND {right})");
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> AppResult<String> {
        if matches!(self.tokens.get(self.pos), Some(Token::Not)) {
            self.pos += 1;
            let inner = self.parse_primary()?;
            return Ok(format!("(NOT {inner})"));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> AppResult<String> {
        match self.tokens.get(self.pos).cloned() {
            Some(Token::LParen) => {
                self.pos += 1;
                let expr = self.parse_or()?;
                if !matches!(self.tokens.get(self.pos), Some(Token::RParen)) {
                    return Err(AppError::BadRequest("missing closing ')' in DSL".into()));
                }
                self.pos += 1;
                Ok(expr)
            }
            Some(Token::Term { field, op, value }) => {
                self.pos += 1;
                Ok(self.emit_term(&field, op, &value))
            }
            Some(Token::FreeText(txt)) => {
                self.pos += 1;
                let p = self.push_param(format!("%{txt}%"));
                Ok(format!(
                    "(COALESCE(domain,'') ILIKE {p} OR COALESCE(url,'') ILIKE {p} OR COALESCE(ip,'') ILIKE {p} OR COALESCE(page_title,'') ILIKE {p})"
                ))
            }
            _ => Err(AppError::BadRequest("unexpected end of DSL expression".into())),
        }
    }

    fn emit_term(&mut self, field: &str, op: Op, value: &str) -> String {
        if field == "tech" || field == "technologies" {
            let p = self.push_param(value.to_string());
            return match op {
                Op::NotEq => format!("NOT ({p} = ANY(technologies))"),
                _ => format!("{p} = ANY(technologies)"),
            };
        }
        if field == "status" || field == "status_code" {
            let p = self.push_param(value.to_string());
            return match op {
                Op::NotEq => format!("COALESCE(status_code::text,'') <> {p}"),
                Op::Like => format!("COALESCE(status_code::text,'') ILIKE '%' || {p} || '%'"),
                Op::Eq => format!("COALESCE(status_code::text,'') = {p}"),
            };
        }
        let col = match field {
            "title" => "page_title",
            other => other,
        };
        match op {
            Op::Eq => {
                let p = self.push_param(value.to_string());
                format!("COALESCE({col},'') = {p}")
            }
            Op::NotEq => {
                let p = self.push_param(value.to_string());
                format!("COALESCE({col},'') <> {p}")
            }
            Op::Like => {
                let p = self.push_param(format!("%{value}%"));
                format!("COALESCE({col},'') ILIKE {p}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_nested_boolean_dsl_parameterized() {
        let c = compile_asset_dsl("type=service AND (domain~api OR status=200)", 1).expect("dsl");
        assert!(c.sql.contains("$1") && c.sql.contains("$2") && c.sql.contains("$3"));
        assert_eq!(c.params, vec!["service", "%api%", "200"]);
    }

    #[test]
    fn rejects_unknown_field_injection() {
        assert!(compile_asset_dsl("pg_sleep=1", 1).is_err());
    }
}
