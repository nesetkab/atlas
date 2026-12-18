pub fn parse(text: &str) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    rows
}

fn column(header: &[String], names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| header.iter().position(|h| h.trim().eq_ignore_ascii_case(n)))
}

pub fn credentials(text: &str) -> Option<Vec<(String, String, String)>> {
    let rows = parse(text);
    let (header, body) = rows.split_first()?;
    let url = column(header, &["url", "website", "login_uri", "login url", "web site", "origin", "hostname"])?;
    let user = column(header, &["username", "login", "login_username", "user", "email", "user name", "login name"])?;
    let pass = column(header, &["password", "login_password", "pass"])?;
    Some(
        body.iter()
            .map(|r| {
                let get = |i: usize| r.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
                let url = get(url);
                let password = r.get(pass).cloned().unwrap_or_default();
                (url, get(user), password)
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_format() {
        let text = "name,url,username,password,note\nexample.com,https://example.com/login,alice,\"p,a\"\"ss\",\n";
        let c = credentials(text).unwrap();
        assert_eq!(c, vec![("https://example.com/login".into(), "alice".into(), "p,a\"ss".into())]);
    }

    #[test]
    fn safari_format() {
        let text = "Title,URL,Username,Password,Notes,OTPAuth\r\nSite,https://a.test/,bob,secret,\"multi\nline\",\r\n";
        let c = credentials(text).unwrap();
        assert_eq!(c, vec![("https://a.test/".into(), "bob".into(), "secret".into())]);
    }

    #[test]
    fn onepassword_format() {
        let text = "\u{feff}Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes\nX,b.test,carol,pw1,,false,false,,\n";
        let c = credentials(text).unwrap();
        assert_eq!(c, vec![("b.test".into(), "carol".into(), "pw1".into())]);
    }

    #[test]
    fn missing_columns() {
        assert!(credentials("a,b,c\n1,2,3\n").is_none());
        assert!(credentials("").is_none());
    }
}
