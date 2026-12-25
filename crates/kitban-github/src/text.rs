use graphql_client::GraphQLQuery;
use kitban_core::ItemId;

use crate::client::Answer;
use crate::{GitHub, Result, Token};

/// GitHub's name for the type of a web address.
#[allow(clippy::upper_case_acronyms)]
type URI = String;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/item_text.graphql"
)]
struct LoadItemText;

/// What an item says, for handing it to someone who cannot see the board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemText {
    pub title: String,
    /// The description, as Markdown. Empty when there is none.
    pub body: String,
    /// Where the issue or pull request is on GitHub. Drafts have no page.
    pub link: Option<String>,
}

impl GitHub {
    /// What an item says now. `None` for an item that is gone or that this
    /// sign-in may not see.
    pub fn item_text(&self, token: &Token, id: &ItemId) -> Result<Option<ItemText>> {
        use load_item_text::{
            LoadItemTextNode as Node, LoadItemTextNodeOnProjectV2ItemContent as Content,
        };

        let variables = load_item_text::Variables { id: id.0.clone() };
        let Answer { data, .. } = self.query::<LoadItemText>(token, variables)?;
        let Some(Node::ProjectV2Item(item)) = data.node else {
            return Ok(None);
        };
        Ok(item.content.map(|content| match content {
            Content::DraftIssue(draft) => ItemText {
                title: draft.title,
                body: draft.body,
                link: None,
            },
            Content::Issue(issue) => ItemText {
                title: issue.title,
                body: issue.body,
                link: Some(issue.url),
            },
            Content::PullRequest(pull) => ItemText {
                title: pull.title,
                body: pull.body,
                link: Some(pull.url),
            },
        }))
    }
}
