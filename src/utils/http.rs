pub fn parse_header(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once(':')?;
    Some((key.trim().to_string(), value.trim().to_string()))
}

pub fn parse_cookies(line: impl Into<String>) -> Vec<String> {
    line.into()
        .split(';')
        .map(str::trim)
        .filter(|cookie| !cookie.is_empty())
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple() {
        assert_eq!(
            parse_header("MyKey: Myvalue"),
            Some(("MyKey".to_string(), "Myvalue".to_string()))
        );
    }

    #[test]
    fn value_contains_colon() {
        assert_eq!(
            parse_header("MyPKey: wow:key"),
            Some(("MyPKey".to_string(), "wow:key".to_string()))
        );
    }

    #[test]
    fn no_colon() {
        assert_eq!(parse_header("NotAHeader"), None);
    }

    #[test]
    fn no_space_after_colon() {
        assert_eq!(
            parse_header("Key:Value"),
            Some(("Key".to_string(), "Value".to_string()))
        );
    }

    #[test]
    fn parses_single_cookie() {
        let result = parse_cookies("session=abc123".to_string());
        assert_eq!(result, vec!["session=abc123"]);
    }

    #[test]
    fn parses_multiple_cookies() {
        let result = parse_cookies("a=1; b=2; c=3".to_string());
        assert_eq!(result, vec!["a=1", "b=2", "c=3"]);
    }

    #[test]
    fn trims_whitespace_around_cookies() {
        let result = parse_cookies("  a=1 ;   b=2  ;c=3   ".to_string());
        assert_eq!(result, vec!["a=1", "b=2", "c=3"]);
    }

    #[test]
    fn empty_input_returns_empty_vec() {
        let result = parse_cookies(String::new());
        assert!(result.is_empty());
    }

    #[test]
    fn whitespace_only_input_returns_empty_vec() {
        let result = parse_cookies("   \t  ".to_string());
        assert!(result.is_empty());
    }

    #[test]
    fn trailing_semicolon_is_ignored() {
        let result = parse_cookies("a=1; b=2;".to_string());
        assert_eq!(result, vec!["a=1", "b=2"]);
    }

    #[test]
    fn leading_semicolon_is_ignored() {
        let result = parse_cookies("; a=1; b=2".to_string());
        assert_eq!(result, vec!["a=1", "b=2"]);
    }

    #[test]
    fn consecutive_semicolons_are_ignored() {
        let result = parse_cookies("a=1;;b=2;;;c=3".to_string());
        assert_eq!(result, vec!["a=1", "b=2", "c=3"]);
    }

    #[test]
    fn only_semicolons_returns_empty_vec() {
        let result = parse_cookies(";;;".to_string());
        assert!(result.is_empty());
    }

    #[test]
    fn semicolons_and_whitespace_only_returns_empty_vec() {
        let result = parse_cookies(" ; ;  ; ".to_string());
        assert!(result.is_empty());
    }

    #[test]
    fn handles_cookie_with_equals_in_value() {
        let result = parse_cookies("token=abc=def==; session=xyz".to_string());
        assert_eq!(result, vec!["token=abc=def==", "session=xyz"]);
    }

    #[test]
    fn handles_cookie_without_value() {
        let result = parse_cookies("flag; session=abc".to_string());
        assert_eq!(result, vec!["flag", "session=abc"]);
    }

    #[test]
    fn preserves_case() {
        let result = parse_cookies("SessionID=AbC; UserName=John".to_string());
        assert_eq!(result, vec!["SessionID=AbC", "UserName=John"]);
    }

    #[test]
    fn handles_tabs_and_newlines() {
        let result = parse_cookies("a=1;\tb=2;\nc=3".to_string());
        assert_eq!(result, vec!["a=1", "b=2", "c=3"]);
    }

    #[test]
    fn returns_owned_strings() {
        let result = {
            let line = "a=1; b=2".to_string();
            parse_cookies(line)
        }; // line اینجا drop می‌شه
        assert_eq!(result, vec!["a=1", "b=2"]);
    }
}
