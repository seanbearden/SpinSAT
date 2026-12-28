use std::fs;
use std::path::Path;

use crate::formula::Formula;

/// Parse a DIMACS CNF file into a Formula.
/// Supports arbitrary clause widths (k-SAT).
/// Allows unused variables, an omitted final `0`, and a SATLIB `%` footer.
/// A clause count that differs from the header is a warning; empty clauses are kept.
pub fn parse_dimacs<P: AsRef<Path>>(path: P) -> Result<Formula, String> {
    let bytes = fs::read(path).map_err(|e| format!("Failed to read file: {}", e))?;
    // Comments may hold any bytes (old files carry Latin-1 names). Elsewhere a
    // byte that is not UTF-8 becomes a replacement character and fails to parse.
    let content = String::from_utf8(bytes)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());

    let mut num_vars = 0usize;
    let mut num_clauses = 0usize;
    let mut clauses: Vec<Vec<i32>> = Vec::new();
    let mut current_clause: Vec<i32> = Vec::new();
    let mut header_found = false;

    for (index, line) in content.lines().enumerate() {
        let line_no = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('c') {
            continue;
        }
        if line == "%" {
            break;
        }
        let mut tokens = line.split_whitespace().peekable();
        if tokens.peek() == Some(&"p") {
            if header_found {
                return Err(format!("Duplicate 'p cnf' header on line {line_no}"));
            }
            tokens.next();
            if !tokens
                .next()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("cnf"))
            {
                return Err(format!("Expected a 'p cnf' header on line {line_no}"));
            }
            num_vars = tokens
                .next()
                .and_then(|token| token.parse().ok())
                .filter(|&count| count <= i32::MAX as usize)
                .ok_or_else(|| format!("Invalid variable count on line {line_no}"))?;
            num_clauses = tokens
                .next()
                .and_then(|token| token.parse().ok())
                .ok_or_else(|| format!("Invalid clause count on line {line_no}"))?;
            if tokens.next().is_some() {
                return Err(format!("Unexpected field in header on line {line_no}"));
            }
            header_found = true;
            continue;
        }
        if !header_found {
            return Err(format!("No 'p cnf' header before data on line {line_no}"));
        }

        for token in tokens {
            let lit: i32 = token
                .parse()
                .map_err(|_| format!("Invalid literal '{token}' on line {line_no}"))?;
            if lit == 0 {
                clauses.push(std::mem::take(&mut current_clause));
            } else if lit.unsigned_abs() as usize > num_vars {
                return Err(format!(
                    "Literal {lit} on line {line_no} exceeds declared variable count {num_vars}"
                ));
            } else {
                current_clause.push(lit);
            }
        }
    }
    // Handle clause not terminated by 0
    if !current_clause.is_empty() {
        clauses.push(current_clause);
    }

    if !header_found {
        return Err("No 'p cnf' header found".into());
    }

    if clauses.len() != num_clauses {
        // A wrong count in the header is common in old benchmark files. Every
        // clause read is kept, so the answer is still about the file's clauses.
        eprintln!(
            "c Warning: header says {} clauses, found {}",
            num_clauses,
            clauses.len()
        );
    }

    Ok(Formula::new(num_vars, clauses))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn write_temp_cnf(content: &str) -> NamedTempFile {
        let mut f = NamedTempFile::new().unwrap();
        f.write_all(content.as_bytes()).unwrap();
        f
    }

    #[test]
    fn test_parse_simple_3sat() {
        let cnf = "c test\np cnf 5 3\n1 -5 4 0\n-1 5 3 0\n-3 -4 0\n";
        let f = write_temp_cnf(cnf);
        let formula = parse_dimacs(f.path()).unwrap();
        assert_eq!(formula.num_vars, 5);
        assert_eq!(formula.num_clauses(), 3);
    }

    #[test]
    fn test_parse_whitespace_comments_and_clause_boundaries() {
        // Comments and blank lines do not interrupt a split clause; each 0
        // closes a clause even when the next one starts on the same line.
        let cnf = "\tc before header\r\n\r\np\tcnf\t5\t3\r\nc after header\r\n\
                   1\t-2\r\n\r\nc within clause\r\n3 0 -5 0\t4 0\r\nc after data\r\n";
        let f = write_temp_cnf(cnf);
        let formula = parse_dimacs(f.path()).unwrap();
        assert_eq!(formula.num_vars, 5);
        assert_eq!(
            formula.into_raw_clauses(),
            [vec![1, -2, 3], vec![-5], vec![4]]
        );
    }

    #[test]
    fn test_parse_unused_variables() {
        // A header may declare variables that never occur, including at the end.
        let f = write_temp_cnf("p cnf 8 1\n2 0\n");
        let formula = parse_dimacs(f.path()).unwrap();
        assert_eq!(formula.num_vars, 8);
        assert_eq!(formula.into_raw_clauses(), [vec![2]]);
    }

    #[test]
    fn test_parse_empty_clauses() {
        // Every zero terminates a clause, even with no preceding literals.
        let f = write_temp_cnf("p cnf 1 3\n0\n1 0 0\n");
        let formula = parse_dimacs(f.path()).unwrap();
        assert_eq!(formula.into_raw_clauses(), [vec![], vec![1], vec![]]);
    }

    #[test]
    fn test_parse_no_header() {
        let cnf = "1 -2 3 0\n";
        let f = write_temp_cnf(cnf);
        let result = parse_dimacs(f.path());
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_comments_only() {
        let cnf = "c just comments\nc nothing here\n";
        let f = write_temp_cnf(cnf);
        let result = parse_dimacs(f.path());
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_with_percent_lines() {
        // SATLIB trailers are not input clauses, even if they look like one.
        let cnf = "p cnf 2 1\n1 2 0\n%\n0\n-1 0\n";
        let f = write_temp_cnf(cnf);
        let formula = parse_dimacs(f.path()).unwrap();
        assert_eq!(formula.into_raw_clauses(), [vec![1, 2]]);
    }

    #[test]
    fn test_parse_nonexistent_file() {
        let result = parse_dimacs("/nonexistent/path/file.cnf");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_empty_file() {
        let f = write_temp_cnf("");
        let result = parse_dimacs(f.path());
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_clause_not_terminated() {
        let cnf = "p cnf 3 1\n1 -2 3\n";
        let f = write_temp_cnf(cnf);
        let formula = parse_dimacs(f.path()).unwrap();
        // End of input closes the nonempty final clause without an explicit 0.
        assert_eq!(formula.into_raw_clauses(), [vec![1, -2, 3]]);
    }
}
