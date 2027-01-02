//! Finds the papers that authors link to their solvers. Only papers with a DOI, which
//! includes everything on arXiv, so that links always lead to a registered paper.

use std::{env, time::Duration};

use reqwest::{header::ACCEPT, redirect::Policy, StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, Result};

const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TITLE_CHARS: usize = 300;

/// Stored with the submission, so that the leaderboard doesn't need to look it up again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paper {
    pub title: String,
    pub authors: String,
    pub year: Option<i32>,
    pub url: String,
}

/// The DOI in a link or reference to a paper, such as `https://arxiv.org/abs/2301.12345`.
fn parse_doi(reference: &str) -> Option<String> {
    let reference = reference.trim();
    let lower = reference.to_ascii_lowercase();
    let after = |prefixes: &[&str]| {
        let prefix = prefixes.iter().find(|p| lower.starts_with(**p))?;
        Some(reference[prefix.len()..].trim_start())
    };
    let arxiv = [
        "arxiv:",
        "https://arxiv.org/abs/",
        "https://arxiv.org/pdf/",
        "https://www.arxiv.org/abs/",
        "https://www.arxiv.org/pdf/",
    ];
    let doi = if let Some(id) = after(&arxiv) {
        let id = id.trim_end_matches(".pdf");
        // The DOI is the same for every version, like the v2 in 2301.12345v2
        let id = match id.rsplit_once('v') {
            Some((id, v)) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => id,
            _ => id,
        };
        format!("10.48550/arXiv.{id}")
    } else {
        let doi = ["https://doi.org/", "https://dx.doi.org/", "http://doi.org/"];
        let doi = after(&doi).or_else(|| after(&["http://dx.doi.org/", "doi:"]));
        doi.unwrap_or(reference).to_string()
    };
    let (registrant, name) = doi.strip_prefix("10.")?.split_once('/')?;
    let valid = !registrant.is_empty()
        && registrant.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !name.is_empty()
        && doi.len() <= 200
        && !doi.chars().any(|c| c.is_whitespace() || c.is_control());
    valid.then_some(doi)
}

/// What doi.org knows about a paper, in the format of citation tools (CSL JSON)
#[derive(Deserialize)]
struct Citation {
    title: Option<String>,
    #[serde(default)]
    author: Vec<Author>,
    issued: Option<Issued>,
}

#[derive(Deserialize)]
struct Author {
    family: Option<String>,
    /// Instead of a family name, for example for organisations
    literal: Option<String>,
}

#[derive(Deserialize)]
struct Issued {
    #[serde(rename = "date-parts", default)]
    date_parts: Vec<Vec<Option<i32>>>,
}

impl Citation {
    fn into_paper(self, url: String) -> Option<Paper> {
        let names: Vec<_> = self
            .author
            .into_iter()
            .filter_map(|author| author.family.or(author.literal))
            .collect();
        let authors = match &names[..] {
            [] => return None,
            [one] => one.clone(),
            [one, two] => format!("{one} and {two}"),
            [first, ..] => format!("{first} et al."),
        };
        let title = plain_text(&self.title?);
        let year = self
            .issued
            .and_then(|issued| *issued.date_parts.first()?.first()?);
        (!title.is_empty()).then_some(Paper {
            title,
            authors: plain_text(&authors),
            year,
            url,
        })
    }
}

/// Titles can contain tags such as `<i>`, and line breaks.
fn plain_text(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        plain += before;
        match after.split_once('>') {
            Some((tag, after))
                if tag.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()) =>
            {
                rest = after;
            }
            _ => {
                plain.push('<');
                rest = after;
            }
        }
    }
    plain += rest;
    let words: Vec<_> = plain.split_whitespace().collect();
    words.join(" ").chars().take(MAX_TITLE_CHARS).collect()
}

/// Look up a paper by its DOI or arXiv link.
pub async fn find(reference: &str) -> Result<Paper> {
    let doi = parse_doi(reference).ok_or_else(|| {
        AppError::BadRequest(
            "This is not a DOI or arXiv link, like https://doi.org/10.1609/aaai.v37i10.26377"
                .to_string(),
        )
    })?;
    // Another address is only used by the tests
    let site = env::var("DOI_URL").unwrap_or_else(|_| "https://doi.org".to_string());
    let citation = fetch(&site, &doi).await.map_err(|e| {
        tracing::warn!("Looking up {doi} failed: {e:#}");
        AppError::Unavailable("doi.org could not be reached, try again later".to_string())
    })?;
    citation
        .and_then(|citation| citation.into_paper(address("https://doi.org", &doi).ok()?.into()))
        .ok_or_else(|| AppError::BadRequest(format!("No paper was found for {doi}")))
}

fn address(site: &str, doi: &str) -> anyhow::Result<Url> {
    let mut url = Url::parse(site)?;
    url.set_path(doi);
    Ok(url)
}

/// `None` if it doesn't exist, or isn't something like a paper.
async fn fetch(site: &str, doi: &str) -> anyhow::Result<Option<Citation>> {
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent("mapf-arena")
        // doi.org passes requests on to the organisation that registered the DOI
        .redirect(Policy::limited(5))
        .https_only(site.starts_with("https:"))
        .build()?;
    let response = client
        .get(address(site, doi)?)
        .header(ACCEPT, "application/vnd.citationstyles.csl+json")
        .send()
        .await?;
    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::NOT_ACCEPTABLE
    ) {
        return Ok(None);
    }
    let body = response.error_for_status()?.bytes().await?;
    Ok(serde_json::from_slice(&body).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_links_to_papers() {
        for (reference, doi) in [
            ("10.1609/aaai.v37i10.26377", "10.1609/aaai.v37i10.26377"),
            (" https://doi.org/10.1007/BF01840371 ", "10.1007/BF01840371"),
            ("http://dx.doi.org/10.1007/BF01840371", "10.1007/BF01840371"),
            ("DOI: 10.24963/ijcai.2021/568", "10.24963/ijcai.2021/568"),
            (
                "https://arxiv.org/abs/2211.13432",
                "10.48550/arXiv.2211.13432",
            ),
            (
                "https://arxiv.org/pdf/2211.13432v2.pdf",
                "10.48550/arXiv.2211.13432",
            ),
            ("arXiv:2211.13432v1", "10.48550/arXiv.2211.13432"),
        ] {
            assert_eq!(parse_doi(reference).as_deref(), Some(doi), "{reference}");
        }
        for reference in [
            "",
            "LaCAM",
            "10.1609",
            "10.1609/",
            "10.x/y",
            "10.1609/a b",
            "https://example.com/10.1609/aaai.v37i10.26377",
            "https://doi.org.example.com/10.1609/x",
        ] {
            assert_eq!(parse_doi(reference), None, "{reference}");
        }
    }

    #[test]
    fn reads_citations() {
        let paper = |json: &str| {
            let citation: Citation = serde_json::from_str(json).unwrap();
            citation.into_paper("url".to_string())
        };
        let found = paper(
            r#"{"title":"On <i>A</i>*\n  for 1 < 2","issued":{"date-parts":[[2023,6]]},
                "author":[{"family":"Li"},{"family":"Chen"},{"literal":"A Group"}]}"#,
        )
        .unwrap();
        assert_eq!(found.title, "On A* for 1 < 2");
        assert_eq!(found.authors, "Li et al.");
        assert_eq!(found.year, Some(2023));

        let found = paper(r#"{"title":"T","author":[{"family":"Li"},{"family":"Ma"}]}"#).unwrap();
        assert_eq!((&*found.authors, found.year), ("Li and Ma", None));
        assert_eq!(paper(r#"{"title":"T"}"#), None);
        assert_eq!(paper(r#"{"author":[{"family":"Li"}]}"#), None);
    }

    #[test]
    fn escapes_addresses() {
        let url = address("https://doi.org", "10.1/a?b#c").unwrap();
        assert_eq!(url.as_str(), "https://doi.org/10.1/a%3Fb%23c");
    }
}
