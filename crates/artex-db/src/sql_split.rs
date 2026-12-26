/// Splits a PostgreSQL script into individual executable statements while properly
/// handling `--` comments, `/* ... */` block comments, single-quoted strings with
/// `''` escapes, and `$tag$...$tag$` dollar-quoted blocks (e.g. PL/pgSQL functions).
pub fn split_pg_statements(sql: &str) -> Vec<String> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut start = 0usize;
    let mut out = Vec::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut block_comment_depth = 0usize;
    let mut dollar_tag: Option<Vec<u8>> = None;

    while i < len {
        if in_line_comment {
            if bytes[i] == b'\n' {
                in_line_comment = false;
            }
            i += 1;
            continue;
        }
        if block_comment_depth > 0 {
            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                block_comment_depth += 1;
                i += 2;
                continue;
            }
            if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                block_comment_depth -= 1;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(ref tag) = dollar_tag {
            if bytes[i..].starts_with(tag) {
                i += tag.len();
                dollar_tag = None;
                continue;
            }
            i += 1;
            continue;
        }
        if in_single {
            if bytes[i] == b'\'' {
                if i + 1 < len && bytes[i + 1] == b'\'' {
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if bytes[i] == b'"' {
                if i + 1 < len && bytes[i + 1] == b'"' {
                    i += 2;
                    continue;
                }
                in_double = false;
            }
            i += 1;
            continue;
        }

        // Outside all quoted / comment regions
        if i + 1 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            block_comment_depth = 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'\'' {
            in_single = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'"' {
            in_double = true;
            i += 1;
            continue;
        }
        if bytes[i] == b'$' {
            if let Some(tag) = parse_dollar_tag(&bytes[i..]) {
                i += tag.len();
                dollar_tag = Some(tag);
                continue;
            }
        }
        if bytes[i] == b';' {
            let stmt = sql[start..i].trim();
            if has_executable_sql(stmt) {
                out.push(stmt.to_string());
            }
            start = i + 1;
        }
        i += 1;
    }

    let tail = sql[start..].trim();
    if has_executable_sql(tail) {
        out.push(tail.to_string());
    }
    out
}

fn parse_dollar_tag(slice: &[u8]) -> Option<Vec<u8>> {
    if slice.first() != Some(&b'$') {
        return None;
    }
    let mut j = 1usize;
    while j < slice.len() {
        let b = slice[j];
        if b == b'$' {
            return Some(slice[..=j].to_vec());
        }
        let valid = if j == 1 {
            b.is_ascii_alphabetic() || b == b'_'
        } else {
            b.is_ascii_alphanumeric() || b == b'_'
        };
        if !valid {
            return None;
        }
        j += 1;
    }
    None
}

fn has_executable_sql(stmt: &str) -> bool {
    stmt.lines().any(|line| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with("--")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PG_SCHEMA_SQL;

    #[test]
    fn splits_real_artex_schema_cleanly() {
        let stmts = split_pg_statements(PG_SCHEMA_SQL);
        assert!(
            stmts.len() >= 100,
            "expected >= 100 DDL statements, got {}",
            stmts.len()
        );
        // Verify dollar-quoted trigger function stays intact in a single statement
        let fn_stmt = stmts
            .iter()
            .find(|s| s.contains("FUNCTION set_updated_at()"))
            .expect("set_updated_at function present");
        assert!(fn_stmt.contains("RETURN NEW; END;"));
        let inet_fn = stmts
            .iter()
            .find(|s| s.contains("FUNCTION try_inet"))
            .expect("try_inet function present");
        assert!(inet_fn.contains("EXCEPTION WHEN others"));
    }
}
