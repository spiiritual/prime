//! Exporting and importing accounts, and importing a Riot redirect token.

use iced::Task;
use platform::secret_clipboard::copy_secret_text;

use ::accounts::profile::AccountProfile;
use ::accounts::transfer::{ImportedAccount, export_account, import_account};
use ::login::requests::{RedirectTokens, parse_redirect_tokens};
use ::login::{AccountId, AuthSession};

use crate::login::LoginMessage;
use crate::{Message, PrimeApp, Status};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AccountExportOutput {
    pub(crate) account_id: AccountId,
    pub(super) display_name: String,
    payload: String,
    pub(super) masked_payload: String,
}

impl AccountExportOutput {
    pub(crate) fn new(account_id: AccountId, display_name: String, payload: String) -> Self {
        let masked_payload = masked_account_export_payload(&payload);

        Self {
            account_id,
            display_name,
            payload,
            masked_payload,
        }
    }
}

pub(crate) fn masked_account_export_payload(payload: &str) -> String {
    const VISIBLE_CHARS: usize = 18;
    const MASK_CHARS: usize = 24;

    let payload = payload.trim();
    let char_count = payload.chars().count();

    if char_count <= VISIBLE_CHARS * 2 {
        return "*".repeat(char_count);
    }

    let prefix = payload.chars().take(VISIBLE_CHARS).collect::<String>();
    let suffix = payload
        .chars()
        .skip(char_count - VISIBLE_CHARS)
        .collect::<String>();

    format!("{prefix}...{}...{suffix}", "*".repeat(MASK_CHARS))
}

impl PrimeApp {
    pub(super) fn request_export_account(&mut self, id: AccountId) -> Task<Message> {
        if self.login.account_export_in_progress {
            return Task::none();
        }
        let Some(account) = self
            .state
            .accounts
            .iter()
            .find(|account| account.id == id)
            .cloned()
        else {
            self.open_account_menu = None;
            self.account_switcher_open = false;
            self.set_status(Status::error("Account profile no longer exists"));
            return Task::none();
        };

        let account_id = account.id;
        let display_name = account.display_name.clone();
        let summary = account.summary();
        self.close_account_surfaces();
        self.set_status(Status::progress(format!("Exporting {summary}")));
        self.login.account_export_in_progress = true;

        Task::perform(
            async move {
                export_account(&account)
                    .map(|payload| AccountExportOutput::new(account_id, display_name, payload))
                    .map_err(|error| error.to_string())
            },
            |value| Message::Login(LoginMessage::AccountExportPrepared(value)),
        )
    }

    pub(super) fn account_export_prepared(
        &mut self,
        result: Result<AccountExportOutput, String>,
    ) -> Task<Message> {
        self.login.account_export_in_progress = false;
        match result {
            Ok(export) => {
                // The export dialog is the result.
                self.clear_progress_status();
                self.login.exported_account = Some(export);
            }
            Err(error) => {
                self.set_status(Status::error(format!("Could not export account: {error}")));
            }
        }

        Task::none()
    }

    pub(super) fn copy_account_export(&mut self) -> Task<Message> {
        let Some(export) = &self.login.exported_account else {
            self.set_status(Status::error(
                "Could not export account: no export is ready",
            ));
            return Task::none();
        };

        let display_name = export.display_name.clone();
        let payload = export.payload.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || copy_secret_text(&payload))
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            },
            move |result| {
                Message::Login(LoginMessage::AccountExportCopied(
                    display_name.clone(),
                    result,
                ))
            },
        )
    }

    pub(super) fn account_export_copied(
        &mut self,
        display_name: String,
        result: Result<(), String>,
    ) -> Task<Message> {
        self.set_status(match result {
            Ok(()) => Status::success(format!(
                "Copied account export for {display_name}; it is kept out of clipboard history"
            )),
            Err(error) => Status::error(format!("Could not copy account export: {error}")),
        });
        Task::none()
    }

    pub(super) fn close_account_export(&mut self) -> Task<Message> {
        self.login.exported_account = None;
        Task::none()
    }

    pub(super) fn open_import_account(&mut self) -> Task<Message> {
        self.close_account_surfaces();
        self.login.show_import_account_prompt = true;
        Task::none()
    }

    pub(super) fn import_account_input_changed(&mut self, value: String) -> Task<Message> {
        if self.login.import_account_in_progress {
            return Task::none();
        }

        self.login.import_account_input = value;
        Task::none()
    }

    pub(super) fn cancel_import_account(&mut self) -> Task<Message> {
        if self.login.import_account_in_progress {
            self.set_status(Status::progress("Importing account"));
            return Task::none();
        }

        self.login.show_import_account_prompt = false;
        self.login.import_account_input.clear();
        Task::none()
    }

    pub(super) fn confirm_import_account(&mut self) -> Task<Message> {
        if self.login.import_account_in_progress || self.update_blocks_new_work() {
            return Task::none();
        }

        if self.login.import_account_input.trim().is_empty() {
            self.set_status(Status::error(
                "Could not import account: paste an account export first",
            ));
            return Task::none();
        }

        let input = self.login.import_account_input.clone();
        let backup_root = self.repo.launcher_backups_dir();
        let existing_accounts = self.state.accounts.clone();

        self.login.import_account_in_progress = true;
        self.set_status(Status::progress("Importing account"));

        Task::perform(
            async move {
                import_account(&input, backup_root, &existing_accounts)
                    .map_err(|error| error.to_string())
            },
            |value| Message::Login(LoginMessage::AccountImported(value)),
        )
    }

    pub(super) fn account_imported(
        &mut self,
        result: Result<ImportedAccount, String>,
    ) -> Task<Message> {
        self.login.import_account_in_progress = false;

        match result {
            Ok(imported) => {
                let account_id = imported.account.id;
                let summary = imported.account.summary();
                let id_note = if imported.id_changed {
                    " with a new local ID"
                } else {
                    ""
                };

                if self
                    .state
                    .accounts
                    .iter()
                    .any(|account| account.id == account_id)
                {
                    self.set_status(Status::error(
                        "Could not import account: imported account ID already exists",
                    ));
                    return Task::none();
                }

                self.state.push_account(imported.account);
                self.account_availability.remove(&account_id);
                self.state.select_account(account_id);
                self.login.show_import_account_prompt = false;
                self.login.import_account_input.clear();
                self.clear_selected_account_views();
                self.set_status(Status::success(format!("Imported {summary}{id_note}")));
                return Task::batch([self.save_task(), self.load_account_tab(account_id)]);
            }
            Err(error) => {
                self.set_status(Status::error(format!("Could not import account: {error}")));
            }
        }

        Task::none()
    }

    pub(super) fn redirect_changed(&mut self, value: String) -> Task<Message> {
        self.login.redirect_input = value;
        Task::none()
    }

    pub(super) fn import_redirect(&mut self) -> Task<Message> {
        let Some(account) = self.state.selected_account_mut() else {
            self.account_switcher_open = false;
            self.set_status(Status::error("Select an account before importing a token"));
            return Task::none();
        };

        match parse_redirect_tokens(&self.login.redirect_input)
            .map_err(|error| error.to_string())
            .and_then(|tokens| redirect_session_for_account(account, tokens))
        {
            Ok(session) => {
                let account_id = account.id;
                let summary = account.summary();
                account.session = Some(session);
                self.login.redirect_input.clear();
                self.set_status(Status::success(format!(
                    "Imported Riot redirect token for {summary}"
                )));
                Task::batch([self.save_task(), self.load_account_tab(account_id)])
            }
            Err(error) => {
                self.set_status(Status::error(format!(
                    "Could not import redirect token: {error}"
                )));
                Task::none()
            }
        }
    }
}

/// Turns imported redirect tokens into a session for this profile, refusing tokens issued for a
/// different Riot account so API calls never act on another account under this profile's name.
fn redirect_session_for_account(
    account: &AccountProfile,
    tokens: RedirectTokens,
) -> Result<AuthSession, String> {
    match tokens.subject() {
        Some(subject) => account
            .check_puuid(&subject)
            .map_err(|error| error.to_string())?,
        None if account.puuid.is_some() => {
            return Err(
                "Prime could not read which Riot account this token belongs to".to_string(),
            );
        }
        None => {}
    }

    Ok(tokens.into_session())
}
