mod access;
mod account;
mod cache;
mod decision;
mod inbox;
mod login;
mod ports;
mod progress;
mod senders;
mod sort;
mod token;
mod undo;
mod user;

pub use access::{AccessError, access_token};
pub use account::{Account, AccountName, InvalidAccount};
pub use cache::{EmailCache, NoCache};
pub use decision::{Decision, Source};
pub use inbox::{ListedEmail, list_inbox};
pub use login::{LoginError, login};
pub use ports::{
    AuthError, Authenticator, DecisionStore, Folder, MailError, MailOrganizer, MailProvider,
    MoveOutcome, StoreError, Target, TokenStore,
};
pub use progress::{NoProgress, Progress, Step};
pub use senders::{SenderCount, count_senders, top_senders};
pub use sort::{Destination, SortError, SortGroup, SortPlan, SortReport, apply_sort, plan_sort};
pub use token::{Provider, Token};
pub use undo::{UndoReport, undo_last_sort};
pub use user::{InvalidUserId, UserId};
