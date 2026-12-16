/// Abstract Teff document element. This is not a serialized format parser.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum DocElement {
    Byte(u8),
    Marker,
    Footnote { summary: Vec<u8>, metadata: Vec<u8> },
}

/// Public view element: markers and human-readable summaries, never metadata.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum PublicElement {
    Byte(u8),
    Marker,
    Summary(Vec<u8>),
}

/// Body B: ordinary bytes only; Teff markers and whole footnotes are absent.
pub fn body_bytes(elements: &[DocElement]) -> Vec<u8> {
    let mut output = Vec::new();
    for element in elements {
        if let DocElement::Byte(byte) = element {
            output.push(*byte);
        }
    }
    output
}

/// Public projection retains markers and summary text, never hidden metadata.
pub fn public_projection(elements: &[DocElement]) -> Vec<PublicElement> {
    elements
        .iter()
        .map(|element| match element {
            DocElement::Byte(byte) => PublicElement::Byte(*byte),
            DocElement::Marker => PublicElement::Marker,
            DocElement::Footnote { summary, .. } => PublicElement::Summary(summary.clone()),
        })
        .collect()
}

/// Map hidden footnote metadata while leaving body bytes and public view unchanged.
pub fn map_hidden_metadata<F>(elements: &[DocElement], mut map: F) -> Vec<DocElement>
where
    F: FnMut(&[u8]) -> Vec<u8>,
{
    elements
        .iter()
        .map(|element| match element {
            DocElement::Byte(byte) => DocElement::Byte(*byte),
            DocElement::Marker => DocElement::Marker,
            DocElement::Footnote { summary, metadata } => DocElement::Footnote {
                summary: summary.clone(),
                metadata: map(metadata),
            },
        })
        .collect()
}
