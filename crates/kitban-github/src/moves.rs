use graphql_client::GraphQLQuery;
use kitban_core::{Move, StatusChange};
use serde::Serialize;

use crate::client::{Answer, messages};
use crate::{Error, GitHub, Result, Token};

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/move_item.graphql"
)]
struct PlaceItem;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/move_item.graphql"
)]
struct SetStatus;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "graphql/schema.graphql",
    query_path = "graphql/move_item.graphql"
)]
struct ClearStatus;

impl GitHub {
    /// Moves an item in its project. `status_field` is the project's
    /// [`LoadedProject::status_field`](crate::LoadedProject::status_field).
    ///
    /// GitHub changes the status first and then the position, so after an error
    /// part of the move may have happened. Load the project again to find out.
    pub fn move_item(
        &self,
        token: &Token,
        change: &Move,
        status_field: Option<&str>,
    ) -> Result<()> {
        let project = change.project.0.clone();
        let item = change.item.0.clone();
        let after = change.after.as_ref().map(|after| after.0.clone());
        let Some(status) = &change.status else {
            return self.mutate::<PlaceItem>(
                token,
                place_item::Variables {
                    project,
                    item,
                    after,
                },
            );
        };
        let field = status_field.ok_or(Error::NoStatusField)?.to_owned();
        match status {
            StatusChange::Set(status) => self.mutate::<SetStatus>(
                token,
                set_status::Variables {
                    project,
                    item,
                    after,
                    field,
                    status: status.0.clone(),
                },
            ),
            StatusChange::Clear => self.mutate::<ClearStatus>(
                token,
                clear_status::Variables {
                    project,
                    item,
                    after,
                    field,
                },
            ),
        }
    }

    /// Runs a mutation. Unlike in a query, any error GitHub reports is a failure.
    fn mutate<Q>(&self, token: &Token, variables: Q::Variables) -> Result<()>
    where
        Q: GraphQLQuery,
        Q::Variables: Serialize,
    {
        let Answer { errors, .. } = self.query::<Q>(token, variables)?;
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Refused(messages(errors).join("; ")))
        }
    }
}
