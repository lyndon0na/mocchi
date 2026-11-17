//! 把公开 RSS 的 `<item>` 解成各站点共用的原始字段。

use roxmltree::Node;

use crate::SourceError;

#[derive(Debug, Clone, Default)]
pub(crate) struct RawItem {
    pub title: String,
    pub link: String,
    pub guid: String,
    pub pub_date: String,
    pub enclosure_url: String,
    pub enclosure_length: u64,
    pub info_hash: String,
    pub size_text: String,
    pub torrent_link: String,
    pub torrent_pub_date: String,
    pub content_length: u64,
}

pub(crate) fn parse_items(xml: &str) -> Result<Vec<RawItem>, SourceError> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| SourceError::Parse(error.to_string()))?;
    let mut items = Vec::new();

    for item in document
        .descendants()
        .filter(|node| node.tag_name().name() == "item")
    {
        let torrent = child(&item, "torrent");
        let enclosure = child(&item, "enclosure");
        items.push(RawItem {
            title: child_text(&item, "title").unwrap_or_default(),
            link: child_text(&item, "link").unwrap_or_default(),
            guid: child_text(&item, "guid").unwrap_or_default(),
            pub_date: child_text(&item, "pubDate").unwrap_or_default(),
            enclosure_url: enclosure
                .and_then(|node| node.attribute("url"))
                .map(str::to_owned)
                .unwrap_or_default(),
            enclosure_length: enclosure
                .and_then(|node| node.attribute("length"))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0),
            info_hash: child_text(&item, "infoHash").unwrap_or_default(),
            size_text: child_text(&item, "size").unwrap_or_default(),
            torrent_link: torrent
                .and_then(|node| child_text(&node, "link"))
                .unwrap_or_default(),
            torrent_pub_date: torrent
                .and_then(|node| child_text(&node, "pubDate"))
                .unwrap_or_default(),
            content_length: torrent
                .and_then(|node| child_text(&node, "contentLength"))
                .and_then(|value| value.parse().ok())
                .unwrap_or(0),
        });
    }

    Ok(items)
}

fn child<'a, 'input>(node: &Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn child_text(node: &Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name)
        .and_then(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}
