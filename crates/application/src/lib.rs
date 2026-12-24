mod access;
mod inbox;
mod login;
mod ports;
mod senders;
mod sort;
mod token;
mod user;

pub use access::{AccessError, access_token};
pub use inbox::{ListedEmail, list_inbox};
pub use login::{LoginError, login};
pub use ports::{
    AuthError, Authenticator, Folder, MailError, MailOrganizer, MailProvider, StoreError, Target,
    TokenStore,
};
pub use senders::{SenderCount, top_senders};
pub use sort::{Destination, SortGroup, SortPlan, SortReport, apply_sort, plan_sort};
pub use token::{Provider, Token};
pub use user::{InvalidUserId, UserId};
