use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::{Dates, Timestamp, ToSpan};

use crate::config::production::Production;

/// A GitHub login: its id and login, and the account's creation date for the key waiting period.
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: u64,
    pub github_id: i64,
    /// `model::Users` needs a login field to compile; nobody logs in by it.
    #[auth(username)]
    pub login: String,
    pub github_created_at: Option<Timestamp>,
    /// Never set: `Authenticatable` needs the field, and a GitHub login has no password.
    #[serde(skip)]
    pub password: Option<PasswordHash>,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl User {
    /// Whether the GitHub account is 30 days old, the age a key needs, so freshly made accounts
    /// farm none. An account whose age GitHub did not send never is old enough.
    pub fn old_enough_for_keys(&self) -> bool {
        self.may_make_keys_at().is_some_and(|at| at.is_past())
    }

    /// Whether the GitHub id is in `OPERATOR_GITHUB_IDS`, read each time and never kept, so an id
    /// taken off the list stops counting after the restart.
    pub fn is_operator(&self) -> bool {
        laravel::config()
            .section::<Production>()
            .operator_github_ids
            .contains(&self.github_id.to_string())
    }

    /// When the GitHub account is 30 days old.
    pub fn may_make_keys_at(&self) -> Option<Timestamp> {
        self.github_created_at.map(|created| created.plus(30.days()))
    }
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            github_id: fake.unique().number(1..=i64::from(i32::MAX)),
            login: fake.unique().user_name(),
            github_created_at: laravel::now().minus(1.year()),
        })
    }
}
