use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{
    AccBlockFilter, SourceLine, clean_label, parse_quoted_prefix, strip_keyword_ci, unquote,
};
use crate::types::{NumericRange, XYAxis, XYChart, XYChartSeries, XYSeriesType};

pub(crate) fn parse_xychart_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<XYChart> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    let horizontal = parse_xychart_header(header)?;

    let mut chart = XYChart {
        title: None,
        horizontal,
        x_axis: XYAxis::default(),
        y_axis: XYAxis::default(),
        series: Vec::new(),
    };
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, None) {
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "title") {
            if !rest.is_empty() {
                chart.title = Some(clean_label(&unquote(rest)));
            }
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "x-axis") {
            chart.x_axis = parse_axis(rest, line_no, line)?;
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "y-axis") {
            chart.y_axis = parse_axis(rest, line_no, line)?;
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "bar") {
            chart
                .series
                .push(parse_series(XYSeriesType::Bar, rest, line_no, line)?);
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "line") {
            chart
                .series
                .push(parse_series(XYSeriesType::Line, rest, line_no, line)?);
            continue;
        }

        warnings.push(
            Diagnostic::warning(
                "XYCHART_UNRECOGNIZED_LINE",
                format!("Unrecognized xychart statement skipped: `{line}`"),
            )
            .at_line(line_no),
        );
    }

    // Auto-derive y-axis range from series data if not explicitly provided.
    if chart.y_axis.range.is_none() {
        chart.y_axis.range = Some(crate::layout::xychart::compute_auto_y_range(&chart.series));
    }

    Ok(chart)
}

fn parse_xychart_header(header: &SourceLine) -> Result<bool> {
    let mut parts = header.text.split_whitespace();
    let kw = parts.next().unwrap_or("").to_ascii_lowercase();
    if kw != "xychart" && kw != "xychart-beta" {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid xychart header '{}'", header.text),
            &header.text,
        ));
    }

    let mut horizontal = false;
    for tok in parts {
        if tok.eq_ignore_ascii_case("horizontal") {
            horizontal = true;
        } else if tok.eq_ignore_ascii_case("vertical") {
            horizontal = false;
        } else {
            return Err(MermaidError::parse_with_snippet(
                header.line_number,
                format!("Unexpected xychart header modifier '{tok}'"),
                &header.text,
            ));
        }
    }

    Ok(horizontal)
}

fn parse_axis(rest: &str, line_no: usize, raw_line: &str) -> Result<XYAxis> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Ok(XYAxis::default());
    }

    let mut title: Option<String> = None;
    let mut rem = trimmed;

    // 1. Optional leading quoted title: `x-axis "Month" ...`
    if rem.starts_with('"')
        && let Some((quoted, after_quote)) = parse_quoted_prefix(rem)
    {
        let cleaned = clean_label(&quoted);
        if !cleaned.is_empty() {
            title = Some(cleaned);
        }
        rem = after_quote.trim_start();
    }

    if rem.is_empty() {
        return Ok(XYAxis {
            title,
            categories: None,
            range: None,
        });
    }

    // 2. Categorical axis `[cat1, cat2, ...]` (possibly preceded by an unquoted title)
    if let Some(open_bracket) = find_unquoted_char(rem, '[') {
        let before = rem[..open_bracket].trim();
        if title.is_none() && !before.is_empty() {
            title = Some(clean_label(&unquote(before)));
        }
        let bracketed = rem[open_bracket..].trim();
        let Some(inner) = bracketed
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
        else {
            return Err(MermaidError::parse_with_snippet(
                line_no,
                "Expected closing `]` in axis categories",
                raw_line,
            ));
        };
        let categories = parse_category_array(inner);
        return Ok(XYAxis {
            title,
            categories: Some(categories),
            range: None,
        });
    }

    // 3. Numeric range `min --> max` (possibly preceded by an unquoted title)
    if let Some(arrow_pos) = rem.find("-->") {
        let left = rem[..arrow_pos].trim();
        let right = rem[arrow_pos + 3..].trim();

        let (extra_title, min_str) = split_optional_title_and_number(left);
        if title.is_none()
            && let Some(t) = extra_title
        {
            title = Some(clean_label(&unquote(t)));
        }

        let min = parse_finite_f64(min_str, line_no, raw_line)?;
        let max = parse_finite_f64(right, line_no, raw_line)?;
        return Ok(XYAxis {
            title,
            categories: None,
            range: Some(NumericRange { min, max }),
        });
    }

    // 4. Title-only axis (unquoted)
    if title.is_none() {
        title = Some(clean_label(&unquote(rem)));
    }

    Ok(XYAxis {
        title,
        categories: None,
        range: None,
    })
}

fn parse_series(
    series_type: XYSeriesType,
    rest: &str,
    line_no: usize,
    raw_line: &str,
) -> Result<XYChartSeries> {
    let trimmed = rest.trim();
    let mut label: Option<String> = None;
    let mut rem = trimmed;

    if rem.starts_with('"')
        && let Some((quoted, after_quote)) = parse_quoted_prefix(rem)
    {
        let cleaned = clean_label(&quoted);
        if !cleaned.is_empty() {
            label = Some(cleaned);
        }
        rem = after_quote.trim_start();
    }

    let Some(open_bracket) = find_unquoted_char(rem, '[') else {
        return Err(MermaidError::parse_with_snippet(
            line_no,
            "Expected `[...]` data array in xychart series",
            raw_line,
        ));
    };

    let before = rem[..open_bracket].trim();
    if label.is_none() && !before.is_empty() {
        label = Some(clean_label(&unquote(before)));
    }

    let bracketed = rem[open_bracket..].trim();
    let Some(inner) = bracketed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
    else {
        return Err(MermaidError::parse_with_snippet(
            line_no,
            "Expected closing `]` in xychart series data",
            raw_line,
        ));
    };

    let mut data = Vec::new();
    for item in inner.split(',') {
        let tok = item.trim();
        if tok.is_empty() {
            continue;
        }
        data.push(parse_finite_f64(tok, line_no, raw_line)?);
    }

    Ok(XYChartSeries {
        series_type,
        label,
        data,
    })
}

fn split_optional_title_and_number(left: &str) -> (Option<&str>, &str) {
    let trimmed = left.trim();
    if let Some((prefix, last_tok)) = trimmed.rsplit_once(char::is_whitespace) {
        let prefix = prefix.trim();
        let last_tok = last_tok.trim();
        if !prefix.is_empty() && last_tok.parse::<f64>().is_ok() {
            return (Some(prefix), last_tok);
        }
    }
    (None, trimmed)
}

fn parse_finite_f64(tok: &str, line_no: usize, raw_line: &str) -> Result<f64> {
    let val = tok.trim().parse::<f64>().map_err(|_| {
        MermaidError::parse_with_snippet(
            line_no,
            format!("Invalid numeric value '{tok}' in xychart"),
            raw_line,
        )
    })?;
    if !val.is_finite() {
        return Err(MermaidError::parse_with_snippet(
            line_no,
            format!("Non-finite numeric value '{tok}' in xychart"),
            raw_line,
        ));
    }
    Ok(val)
}

fn parse_category_array(inner: &str) -> Vec<String> {
    let mut categories = Vec::new();
    let mut start = 0usize;
    let mut in_quote = false;
    let mut prev_escape = false;

    for (idx, ch) in inner.char_indices() {
        if in_quote {
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
            continue;
        }
        match ch {
            '"' => in_quote = true,
            ',' => {
                let item = inner[start..idx].trim();
                if !item.is_empty() {
                    categories.push(clean_label(&unquote(item)));
                }
                start = idx + 1;
            }
            _ => {}
        }
    }

    let last = inner[start..].trim();
    if !last.is_empty() {
        categories.push(clean_label(&unquote(last)));
    }
    categories
}

fn find_unquoted_char(s: &str, target: char) -> Option<usize> {
    let mut in_quote = false;
    let mut prev_escape = false;
    for (idx, ch) in s.char_indices() {
        if in_quote {
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
            continue;
        }
        if ch == '"' {
            in_quote = true;
        } else if ch == target {
            return Some(idx);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::Diagram;

    fn parse_xy(input: &str) -> XYChart {
        let (diagram, _) = parse_diagram(input).expect("xychart should parse");
        match diagram {
            Diagram::XYChart(c) => c,
            other => panic!("expected XYChart, got {other:?}"),
        }
    }

    #[test]
    fn parses_vertical_xychart_with_categories_ranges_and_labeled_series() {
        let input = r#"
xychart-beta
    title "季度营收 &amp; 增长"
    x-axis "季度" ["一季度", 二季度, "三季度, 含促销", 四季度]
    y-axis "金额 (万元)" -25.5 --> 150.75
    bar "营收" [50, 75.5, 110.25, 140]
    line "利润" [-10.5, 12.0, 28.5, 45.2]
"#;
        let c = parse_xy(input);
        assert!(!c.horizontal);
        assert_eq!(c.title.as_deref(), Some("季度营收 & 增长"));
        assert_eq!(c.x_axis.title.as_deref(), Some("季度"));
        assert_eq!(
            c.x_axis.categories.as_deref(),
            Some(
                &[
                    "一季度".to_string(),
                    "二季度".to_string(),
                    "三季度, 含促销".to_string(),
                    "四季度".to_string()
                ][..]
            )
        );
        assert_eq!(c.y_axis.title.as_deref(), Some("金额 (万元)"));
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: -25.5,
                max: 150.75
            })
        );
        assert_eq!(c.series.len(), 2);
        assert_eq!(c.series[0].series_type, XYSeriesType::Bar);
        assert_eq!(c.series[0].label.as_deref(), Some("营收"));
        assert_eq!(c.series[0].data, vec![50.0, 75.5, 110.25, 140.0]);
        assert_eq!(c.series[1].series_type, XYSeriesType::Line);
        assert_eq!(c.series[1].label.as_deref(), Some("利润"));
        assert_eq!(c.series[1].data, vec![-10.5, 12.0, 28.5, 45.2]);
    }

    #[test]
    fn parses_horizontal_numeric_x_axis_and_auto_derives_y_range() {
        let input = r#"
xychart horizontal
    x-axis 0 --> 10
    y-axis "Latency (ms)"
    bar [10, 20, 30]
"#;
        let c = parse_xy(input);
        assert!(c.horizontal);
        assert_eq!(
            c.x_axis.range,
            Some(NumericRange {
                min: 0.0,
                max: 10.0
            })
        );
        assert_eq!(c.y_axis.title.as_deref(), Some("Latency (ms)"));
        let y_range = c.y_axis.range.expect("y range auto-derived");
        assert_eq!(y_range.min, 0.0);
        assert!(y_range.max > 30.0);
    }

    #[test]
    fn reports_line_number_on_invalid_series_number() {
        let input = "xychart-beta\n    x-axis [A, B]\n    bar [10, bad_num]\n";
        let err = parse_diagram(input).unwrap_err();
        match err {
            MermaidError::Parse { line, .. } => assert_eq!(line, 3),
            other => panic!("expected Parse error at line 3, got {other:?}"),
        }
    }

    #[test]
    fn handles_unquoted_titles_and_negative_only_auto_range() {
        let input = r#"
xychart
    title Monthly<br/>Delta
    x-axis Month [Jan, Feb, Mar]
    y-axis Temp
    line [-30.0, -20.0, -10.0]
"#;
        let c = parse_xy(input);
        assert_eq!(c.title.as_deref(), Some("Monthly\nDelta"));
        assert_eq!(c.x_axis.title.as_deref(), Some("Month"));
        assert_eq!(c.y_axis.title.as_deref(), Some("Temp"));
        let r = c.y_axis.range.unwrap();
        assert!(r.min < -30.0);
        assert!(r.max > -10.0);
    }
}
