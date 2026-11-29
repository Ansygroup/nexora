//! RBAC policy table (02 §4). Tested exhaustively (SEC-04).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
    Viewer,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "admin" => Some(Role::Admin),
            "member" => Some(Role::Member),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
            Role::Viewer => "viewer",
        }
    }
}

/// Who is acting: a tenant member, or an agent through the Tool Gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    User(Role),
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// read projects / reports / plans / drafts
    ReadData,
    /// create project / start analysis / generate plan or site
    CreateWork,
    /// change plan_items / leads status
    UpdateItems,
    /// request publishing (creates an approval)
    RequestPublish,
    /// approve or reject an approval
    DecideApproval,
    Rollback,
    /// tenant settings / members / audit log
    ManageTenant,
    /// delete the owner membership
    RemoveOwner,
    /// any L3 action — not available in the MVP for anyone
    L3,
}

pub const ALL_ACTIONS: [Action; 9] = [
    Action::ReadData,
    Action::CreateWork,
    Action::UpdateItems,
    Action::RequestPublish,
    Action::DecideApproval,
    Action::Rollback,
    Action::ManageTenant,
    Action::RemoveOwner,
    Action::L3,
];

pub fn allowed(actor: Actor, action: Action) -> bool {
    use Action::*;
    use Role::*;
    match actor {
        Actor::Agent => matches!(action, ReadData | RequestPublish),
        Actor::User(role) => match action {
            ReadData => true,
            CreateWork | UpdateItems | RequestPublish => matches!(role, Owner | Admin | Member),
            DecideApproval | Rollback | ManageTenant => matches!(role, Owner | Admin),
            RemoveOwner => role == Owner,
            L3 => false,
        },
    }
}

pub fn require(role: Role, action: Action) -> Result<(), crate::http::error::ApiError> {
    if allowed(Actor::User(role), action) {
        Ok(())
    } else {
        Err(crate::http::error::ApiError::Forbidden("role_not_allowed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    /// SEC-04: the matrix in 02-core-api §4, row by row (O, A, M, V, Agent).
    #[test]
    fn rbac_matrix_matches_blueprint() {
        let table: &[(Action, [bool; 5])] = &[
            (ReadData, [true, true, true, true, true]),
            (CreateWork, [true, true, true, false, false]),
            (UpdateItems, [true, true, true, false, false]),
            (RequestPublish, [true, true, true, false, true]),
            (DecideApproval, [true, true, false, false, false]),
            (Rollback, [true, true, false, false, false]),
            (ManageTenant, [true, true, false, false, false]),
            (RemoveOwner, [true, false, false, false, false]),
            (L3, [false, false, false, false, false]),
        ];
        assert_eq!(table.len(), ALL_ACTIONS.len());
        let actors = [
            Actor::User(Role::Owner),
            Actor::User(Role::Admin),
            Actor::User(Role::Member),
            Actor::User(Role::Viewer),
            Actor::Agent,
        ];
        for (action, row) in table {
            for (i, actor) in actors.iter().enumerate() {
                assert_eq!(allowed(*actor, *action), row[i], "{actor:?} x {action:?}");
            }
        }
    }
}
