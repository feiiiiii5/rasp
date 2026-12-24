use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SveltePart {
    Options,
    Scripts,
    Markup,
    Styles,
}

impl SveltePart {
    const ALL: [Self; 4] = [Self::Options, Self::Scripts, Self::Markup, Self::Styles];

    const fn name(self) -> &'static str {
        match self {
            Self::Options => "options",
            Self::Scripts => "scripts",
            Self::Markup => "markup",
            Self::Styles => "styles",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub(crate) struct SvelteSortOrder(Option<[SveltePart; 4]>);

impl SvelteSortOrder {
    #[cfg(feature = "markup")]
    pub(super) fn parts(self) -> impl Iterator<Item = SveltePart> {
        self.0.into_iter().flatten()
    }
}

impl Default for SvelteSortOrder {
    fn default() -> Self {
        Self(Some(SveltePart::ALL))
    }
}

impl TryFrom<String> for SvelteSortOrder {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text == "none" {
            return Ok(Self(None));
        }
        let parts: Option<Vec<SveltePart>> = text
            .split('-')
            .map(|name| SveltePart::ALL.into_iter().find(|part| part.name() == name))
            .collect();
        parts
            .and_then(|parts| <[SveltePart; 4]>::try_from(parts).ok())
            .filter(|parts| SveltePart::ALL.iter().all(|part| parts.contains(part)))
            .map(|parts| Self(Some(parts)))
            .ok_or_else(|| {
                format!("`{text}` is not `none` or an order of options, scripts, markup and styles")
            })
    }
}

impl From<SvelteSortOrder> for String {
    fn from(order: SvelteSortOrder) -> Self {
        order.0.map_or_else(
            || "none".to_owned(),
            |parts| parts.map(SveltePart::name).join("-"),
        )
    }
}
