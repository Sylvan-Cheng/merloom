use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{
    AccBlockFilter, SourceLine, clean_label, parse_quoted_prefix, strip_keyword_ci, unquote,
};
use crate::types::{PieChart, PieSlice};

pub(crate) fn parse_pie_chart_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<PieChart> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    let (show_data, header_title) = parse_pie_header(header)?;

    let mut chart = PieChart {
        title: header_title,
        show_data,
        slices: Vec::new(),
    };
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, None) {
            continue;
        }

        if line.eq_ignore_ascii_case("showdata") {
            chart.show_data = true;
            continue;
        }

        if let Some(rest) = strip_keyword_ci(line, "title") {
            if !rest.is_empty() {
                chart.title = Some(clean_label(&unquote(rest)));
            }
            continue;
        }

        // Slice line: `"Label" : 42.5`
        let Some((raw_label, after_quote)) = parse_quoted_prefix(line) else {
            return Err(MermaidError::parse_with_snippet(
                line_no,
                "Expected pie slice in format `\"Label\" : <value>`",
                line,
            ));
        };

        let Some(after_colon) = after_quote.trim_start().strip_prefix(':') else {
            return Err(MermaidError::parse_with_snippet(
                line_no,
                "Expected `:` between pie slice label and value",
                line,
            ));
        };

        let val_str = after_colon.trim();
        let value = val_str.parse::<f64>().map_err(|_| {
            MermaidError::parse_with_snippet(
                line_no,
                format!("Invalid numeric pie slice value '{val_str}'"),
                line,
            )
        })?;

        if !value.is_finite() {
            return Err(MermaidError::parse_with_snippet(
                line_no,
                format!("Non-finite pie slice value '{val_str}'"),
                line,
            ));
        }

        let label = clean_label(&raw_label);
        if value <= 0.0 {
            warnings.push(
                Diagnostic::warning(
                    "PIE_NON_POSITIVE_SLICE",
                    format!("Skipped non-positive pie slice '{label}' ({value})"),
                )
                .at_line(line_no),
            );
            continue;
        }

        chart.slices.push(PieSlice { label, value });
    }

    if chart.slices.is_empty() {
        return Err(MermaidError::parse(
            header.line_number,
            "Pie chart must contain at least one positive slice",
        ));
    }

    Ok(chart)
}

fn parse_pie_header(header: &SourceLine) -> Result<(bool, Option<String>)> {
    let Some(mut rest) = strip_keyword_ci(&header.text, "pie") else {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid pie chart header '{}'", header.text),
            &header.text,
        ));
    };

    let mut show_data = false;
    let mut title: Option<String> = None;

    if let Some(after_sd) = strip_keyword_ci(rest, "showData") {
        show_data = true;
        rest = after_sd;
    }

    if let Some(after_title) = strip_keyword_ci(rest, "title") {
        if !after_title.is_empty() {
            title = Some(clean_label(&unquote(after_title)));
        }
        return Ok((show_data, title));
    }

    if !rest.is_empty() {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Unexpected token in pie header: '{rest}'"),
            &header.text,
        ));
    }

    Ok((show_data, title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::{Diagram, DiagramType};

    #[test]
    fn parses_pie_show_data_header_title_and_unicode_slices() {
        let input = r#"
pie showData title 语言分布 &amp; 占比
    "中文<br/>简体" : 42.5
    "English" : 30
    "日本語" : 15.5
    "Русский" : 12
"#;
        let (diagram, warnings) = parse_diagram(input).unwrap();
        assert_eq!(diagram.diagram_type(), DiagramType::Pie);
        assert!(warnings.is_empty());
        let Diagram::Pie(pie) = diagram else {
            panic!("expected Pie");
        };
        assert!(pie.show_data);
        assert_eq!(pie.title.as_deref(), Some("语言分布 & 占比"));
        assert_eq!(pie.slices.len(), 4);
        assert_eq!(pie.slices[0].label, "中文\n简体");
        assert_eq!(pie.slices[0].value, 42.5);
        assert_eq!(pie.slices[2].label, "日本語");
        assert_eq!(pie.slices[3].label, "Русский");
    }

    #[test]
    fn parses_separate_title_line_and_warns_on_non_positive_slices() {
        let input = r#"
pie
    title Traffic Sources
    "Direct" : 60
    "Empty" : 0
    "Negative" : -5
    "Search" : 40
"#;
        let (diagram, warnings) = parse_diagram(input).unwrap();
        let Diagram::Pie(pie) = diagram else {
            panic!("expected Pie");
        };
        assert!(!pie.show_data);
        assert_eq!(pie.title.as_deref(), Some("Traffic Sources"));
        assert_eq!(pie.slices.len(), 2);
        assert_eq!(warnings.len(), 2);
        assert_eq!(warnings[0].code, "PIE_NON_POSITIVE_SLICE");
        assert_eq!(warnings[0].line, Some(5));
        assert_eq!(warnings[1].line, Some(6));
    }

    #[test]
    fn errors_when_zero_valid_slices_or_invalid_syntax() {
        let empty_slices = "pie\n    \"Zero\" : 0\n";
        assert!(parse_diagram(empty_slices).is_err());

        let bad_value = "pie\n    title Test\n    \"A\" : nope\n";
        let err = parse_diagram(bad_value).unwrap_err();
        match err {
            MermaidError::Parse { line, .. } => assert_eq!(line, 3),
            other => panic!("expected Parse error at line 3, got {other:?}"),
        }
    }

    #[test]
    fn handles_escaped_quotes_and_semicolon_separated_pie() {
        let input = "pie; showData; title \"Quoted &amp; Title\"; \"Say \\\"Hi\\\"\" : 12.5; \"Other\" : 87.5";
        let (diagram, warnings) = parse_diagram(input).unwrap();
        assert!(warnings.is_empty());
        let Diagram::Pie(pie) = diagram else {
            panic!("expected Pie");
        };
        assert!(pie.show_data);
        assert_eq!(pie.title.as_deref(), Some("Quoted & Title"));
        assert_eq!(pie.slices[0].label, "Say \"Hi\"");
        assert_eq!(pie.slices[0].value, 12.5);
        assert_eq!(pie.slices[1].value, 87.5);
    }
}
