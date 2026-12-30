use serde::{Deserialize, Serialize};

use serde_json::{json, Value};

use std::collections::{HashMap, HashSet};

use std::io::Write;

use std::path::{Path, PathBuf};

use std::sync::{Mutex, RwLock};


use crate::util;

use crate::util::{LockExt, RwLockExt};

use crate::effects;

mod model;
pub use self::model::*;

mod diff;
use self::diff::*;

mod journal;
pub use self::journal::*;

mod migrate;
pub use self::migrate::{data_version_doctor_lines, data_version_report,
    run_startup_migration, MigrationOutcome, MigrationStatus, CURRENT_DATA_VERSION};

mod ops;
pub(crate) use self::ops::*;

mod index;
pub(crate) use self::index::*;

mod memindex;
pub use self::memindex::*;

mod proactive;
pub use self::proactive::*;

mod reminders;
pub use self::reminders::{
    reminder_options, ReminderCandidate, ReminderChoice, ReminderRun, REMINDER_CATEGORIES,
};

#[cfg(test)]
mod tests;
