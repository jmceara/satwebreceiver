// SPDX-License-Identifier: GPL-3.0-or-later

//! The library of composition recipes (task 104): the recipes an operator saved, kept as one small
//! JSON file each in a folder of the data directory (`image-recipes/`), the way the library of colour
//! tables of task 103 keeps its tables.
//!
//! A recipe is data and untrusted input: it is read by [`Recipe::from_json`] against the operations
//! of the build before it is stored, it is stored in its **canonical** JSON form (every parameter
//! written out, [`Recipe::to_json`]), and its size, the number of recipes and the characters of an
//! identifier are bounded. The identifier is part of a path, so it is checked, never repaired: lower
//! case letters, digits and single dashes. A file is written to a temporary name and renamed, an
//! existing recipe is replaced only when the caller says so, and the identifiers of the built-in
//! examples ([`swr_image_proc::compose::examples`]) cannot be taken. A file that is not a valid
//! recipe, or whose name and content disagree, is not listed and is never read as a recipe.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Value, json};
use swr_image_proc::Registry;
use swr_image_proc::compose::{Recipe, RecipeError, examples};

/// The folder of the library, under the data directory.
pub const FOLDER: &str = "image-recipes";
/// Most recipes the library holds.
pub const MAX_RECIPES: usize = 64;
/// Most characters of an identifier.
pub const MAX_ID_CHARS: usize = 48;
/// Largest recipe, as the canonical JSON that is stored, in octets.
pub const MAX_RECIPE_BYTES: usize = 64 * 1024;
/// Largest file the library reads back: the recipe and what surrounds it.
const MAX_FILE_BYTES: u64 = MAX_RECIPE_BYTES as u64 + 1024;

/// Writes and deletes are one at a time, so two requests cannot both find a name free.
static WRITING: Mutex<()> = Mutex::new(());

/// Why the library did not do what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryError {
    /// The identifier is not 1 to [`MAX_ID_CHARS`] lower case letters, digits and single dashes.
    InvalidId,
    /// The recipe is not valid.
    Invalid(RecipeError),
    /// The recipe is larger than [`MAX_RECIPE_BYTES`] once written out.
    TooLarge,
    /// A recipe, or a built-in example, already has the identifier and replacing was not asked.
    Exists,
    /// The library holds [`MAX_RECIPES`] recipes.
    Full,
    /// No recipe has the identifier.
    NotFound,
    /// The folder cannot be read or written now.
    Unavailable,
}

/// A recipe of the library.
#[derive(Clone, Debug)]
pub struct SavedRecipe {
    /// The identifier.
    pub id: String,
    /// The recipe, checked.
    pub recipe: Recipe,
    /// The recipe as canonical JSON.
    pub json: Value,
    /// When it was first saved (UTC).
    pub created_at: String,
    /// When it was last saved (UTC).
    pub updated_at: String,
}

/// The recipes of one folder.
#[derive(Clone, Debug)]
pub struct RecipeLibrary {
    directory: PathBuf,
}

/// Whether `id` can be the identifier of a saved recipe: 1 to [`MAX_ID_CHARS`] lower case ASCII
/// letters, digits and dashes, starting and ending with a letter or a digit, no two dashes in a row.
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
}

fn is_example(id: &str) -> bool {
    examples().iter().any(|example| example.id == id)
}

impl RecipeLibrary {
    /// The library kept in `directory` (created when the first recipe is saved).
    #[must_use]
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn path_of(&self, id: &str) -> PathBuf {
        self.directory.join(format!("{id}.json"))
    }

    /// The recipes, by identifier. A file that is not a valid recipe is left out.
    #[must_use]
    pub fn list(&self) -> Vec<SavedRecipe> {
        let Ok(listing) = fs::read_dir(&self.directory) else {
            return Vec::new();
        };
        let mut found: Vec<SavedRecipe> = listing
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|x| x == "json"))
            .take(MAX_RECIPES * 2)
            .filter_map(|entry| {
                let id = entry.path().file_stem()?.to_str()?.to_owned();
                read_file(&entry.path(), &id)
            })
            .collect();
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }

    /// The recipe `id`.
    ///
    /// # Errors
    ///
    /// [`LibraryError::InvalidId`], [`LibraryError::NotFound`].
    pub fn get(&self, id: &str) -> Result<SavedRecipe, LibraryError> {
        if !is_valid_id(id) {
            return Err(LibraryError::InvalidId);
        }
        read_file(&self.path_of(id), id).ok_or(LibraryError::NotFound)
    }

    /// Checks `value` and saves it as the recipe `id`. Returns the saved recipe and whether it is
    /// new. An existing recipe, or a built-in example, is never replaced unless `replace` is set
    /// (and an example never is).
    ///
    /// # Errors
    ///
    /// [`LibraryError`].
    pub fn save(
        &self,
        id: &str,
        value: &Value,
        replace: bool,
    ) -> Result<(SavedRecipe, bool), LibraryError> {
        if !is_valid_id(id) {
            return Err(LibraryError::InvalidId);
        }
        let recipe =
            Recipe::from_json(value, &Registry::standard()).map_err(LibraryError::Invalid)?;
        let json = recipe.to_json();
        let text = serde_json::to_string(&json).map_err(|_| LibraryError::Unavailable)?;
        if text.len() > MAX_RECIPE_BYTES {
            return Err(LibraryError::TooLarge);
        }
        if is_example(id) {
            return Err(LibraryError::Exists);
        }
        let _guard = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let existing = self.list();
        let before = existing.iter().find(|saved| saved.id == id);
        if before.is_some() && !replace {
            return Err(LibraryError::Exists);
        }
        if before.is_none() && existing.len() >= MAX_RECIPES {
            return Err(LibraryError::Full);
        }
        let now = swr_storage::layout::utc_timestamp(SystemTime::now());
        let saved = SavedRecipe {
            id: id.to_owned(),
            recipe,
            json,
            created_at: before.map_or_else(|| now.clone(), |saved| saved.created_at.clone()),
            updated_at: now,
        };
        self.write(&saved)?;
        Ok((saved, before.is_none()))
    }

    /// Removes the recipe `id` from the library. Nothing that was made with it changes: a stored
    /// version carries its own recipe.
    ///
    /// # Errors
    ///
    /// [`LibraryError::InvalidId`], [`LibraryError::NotFound`] (also for a built-in example, which
    /// is not in the library), [`LibraryError::Unavailable`].
    pub fn delete(&self, id: &str) -> Result<(), LibraryError> {
        if !is_valid_id(id) {
            return Err(LibraryError::InvalidId);
        }
        let _guard = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = self.path_of(id);
        if read_file(&path, id).is_none() {
            return Err(LibraryError::NotFound);
        }
        fs::remove_file(&path).map_err(|_| LibraryError::Unavailable)
    }

    /// Writes `saved` to a temporary file, then renames it over its name: a reader sees the old
    /// recipe or the new one, never half of it.
    fn write(&self, saved: &SavedRecipe) -> Result<(), LibraryError> {
        swr_core::permissions::create_data_dirs(&self.directory)
            .map_err(|_| LibraryError::Unavailable)?;
        let target = self.path_of(&saved.id);
        let temporary = self.directory.join(format!("{}.json.tmp", saved.id));
        let document = json!({
            "version": 1,
            "id": saved.id,
            "createdAt": saved.created_at,
            "updatedAt": saved.updated_at,
            "recipe": saved.json,
        });
        let bytes = serde_json::to_vec_pretty(&document).map_err(|_| LibraryError::Unavailable)?;
        let mut file = fs::File::create(&temporary).map_err(|_| LibraryError::Unavailable)?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| {
                let _ = fs::remove_file(&temporary);
                LibraryError::Unavailable
            })?;
        drop(file);
        fs::rename(&temporary, &target).map_err(|_| {
            let _ = fs::remove_file(&temporary);
            LibraryError::Unavailable
        })
    }
}

/// Reads and checks one file of the library: a document of version 1 whose identifier is the name of
/// the file and whose recipe is valid.
fn read_file(path: &std::path::Path, id: &str) -> Option<SavedRecipe> {
    if !is_valid_id(id) {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    let document: Value = serde_json::from_slice(&bytes).ok()?;
    if document.get("version")?.as_u64()? != 1 || document.get("id")?.as_str()? != id {
        return None;
    }
    let recipe = Recipe::from_json(document.get("recipe")?, &Registry::standard()).ok()?;
    let text = |name: &str| document.get(name)?.as_str().map(str::to_owned);
    Some(SavedRecipe {
        id: id.to_owned(),
        json: recipe.to_json(),
        recipe,
        created_at: text("createdAt")?,
        updated_at: text("updatedAt")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(name: &str, channel: &str) -> Value {
        json!({"schema": 1, "name": name, "roles": {
            "red": {"channel": channel, "chain": [{"id": "invert"}]},
            "green": {"channel": "2"}, "blue": {"channel": "7"}}})
    }

    fn library() -> (tempfile::TempDir, RecipeLibrary) {
        let dir = tempfile::tempdir().unwrap();
        let library = RecipeLibrary::new(dir.path().join(FOLDER));
        (dir, library)
    }

    #[test]
    fn an_identifier_is_lower_case_letters_digits_and_single_dashes() {
        for good in [
            "a",
            "my-recipe",
            "ir-7-13-15",
            "0",
            &"a".repeat(MAX_ID_CHARS),
        ] {
            assert!(is_valid_id(good), "{good}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "a--b",
            "A",
            "a b",
            "a_b",
            "../x",
            "a/b",
            "é",
            &"a".repeat(MAX_ID_CHARS + 1),
        ] {
            assert!(!is_valid_id(bad), "{bad}");
        }
    }

    #[test]
    fn a_recipe_is_saved_listed_read_and_deleted() {
        let (_dir, library) = library();
        assert!(library.list().is_empty());
        let (saved, created) = library.save("mine", &recipe("Mine", "13"), false).unwrap();
        assert!(created);
        assert_eq!(saved.recipe.name(), "Mine");
        // Stored in canonical form: every parameter written out, the schema first.
        let stored: Value =
            serde_json::from_slice(&fs::read(library.path_of("mine")).unwrap()).unwrap();
        assert_eq!(stored["recipe"], saved.recipe.to_json());
        assert_eq!(
            stored["recipe"]["roles"]["red"]["chain"][0],
            json!({"id": "invert", "version": 1, "parameters": {}})
        );
        let listed = library.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "mine");
        assert_eq!(listed[0].json, saved.json);
        assert_eq!(library.get("mine").unwrap().created_at, saved.created_at);
        library.delete("mine").unwrap();
        assert!(library.list().is_empty());
        assert_eq!(library.get("mine").unwrap_err(), LibraryError::NotFound);
        assert_eq!(library.delete("mine").unwrap_err(), LibraryError::NotFound);
        // No temporary file is left behind.
        let leftovers: Vec<_> = fs::read_dir(library.directory.clone())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    #[test]
    fn an_existing_recipe_is_replaced_only_when_asked() {
        let (_dir, library) = library();
        let (first, _) = library.save("mine", &recipe("One", "13"), false).unwrap();
        assert_eq!(
            library
                .save("mine", &recipe("Two", "13"), false)
                .unwrap_err(),
            LibraryError::Exists
        );
        assert_eq!(library.get("mine").unwrap().recipe.name(), "One");
        let (second, created) = library.save("mine", &recipe("Two", "14"), true).unwrap();
        assert!(!created);
        assert_eq!(second.recipe.name(), "Two");
        assert_eq!(
            second.recipe.channel(swr_image_proc::compose::Role::Red),
            "14"
        );
        // The creation time is kept, the update time is the new one.
        assert_eq!(second.created_at, first.created_at);
        assert_eq!(library.list().len(), 1);
    }

    #[test]
    fn a_built_in_example_cannot_be_taken_or_removed() {
        let (_dir, library) = library();
        for example in examples() {
            assert_eq!(
                library
                    .save(example.id, &recipe("x", "13"), true)
                    .unwrap_err(),
                LibraryError::Exists,
                "{}",
                example.id
            );
            assert_eq!(
                library.delete(example.id).unwrap_err(),
                LibraryError::NotFound
            );
        }
    }

    #[test]
    fn a_recipe_that_is_not_valid_is_refused_and_nothing_is_written() {
        let (_dir, library) = library();
        let mut bad = recipe("Bad", "13");
        bad["roles"]["green"]["channel"] = json!("1 3");
        match library.save("bad", &bad, false).unwrap_err() {
            LibraryError::Invalid(error) => {
                assert_eq!(
                    (error.field.as_str(), error.code),
                    ("roles.green.channel", "channel")
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            library
                .save("../etc", &recipe("x", "13"), false)
                .unwrap_err(),
            LibraryError::InvalidId
        );
        assert!(!library.directory.exists());
    }

    #[test]
    fn the_number_and_the_size_of_the_recipes_are_bounded() {
        let (_dir, library) = library();
        for n in 0..MAX_RECIPES {
            library
                .save(&format!("r{n}"), &recipe("R", "13"), false)
                .unwrap();
        }
        assert_eq!(
            library
                .save("one-more", &recipe("R", "13"), false)
                .unwrap_err(),
            LibraryError::Full
        );
        // Replacing one of them is not adding one.
        library.save("r3", &recipe("Other", "13"), true).unwrap();
        assert_eq!(library.list().len(), MAX_RECIPES);
        library.delete("r0").unwrap();
        library.save("one-more", &recipe("R", "13"), false).unwrap();

        // A recipe whose tables make it larger than the limit.
        let (_dir, library) = self::library();
        let table = (0..1_500)
            .map(|n| (n % 10).to_string())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(table.len() < swr_image_proc::format::MAX_TEXT_BYTES);
        let mut big = recipe("Big", "13");
        let step = json!({"id": "lut", "parameters": {"preset": "custom", "custom": table}});
        big["roles"]["red"]["chain"] = Value::Array(vec![step.clone(); 16]);
        big["roles"]["green"]["chain"] = Value::Array(vec![step; 16]);
        assert_eq!(
            library.save("big", &big, false).unwrap_err(),
            LibraryError::TooLarge
        );
    }

    #[test]
    fn a_file_that_is_not_a_valid_recipe_is_not_listed() {
        let (_dir, library) = library();
        library.save("good", &recipe("Good", "13"), false).unwrap();
        let folder = library.directory.clone();
        fs::write(folder.join("broken.json"), b"{ not json").unwrap();
        // The name and the identifier inside disagree.
        let stored = fs::read_to_string(folder.join("good.json")).unwrap();
        fs::write(folder.join("other.json"), &stored).unwrap();
        // A recipe the build no longer reads.
        let mut changed: Value = serde_json::from_str(&stored).unwrap();
        changed["id"] = json!("old");
        changed["recipe"]["roles"]["red"]["chain"][0]["id"] = json!("vanished");
        fs::write(folder.join("old.json"), changed.to_string()).unwrap();
        // Not a file of the library.
        fs::write(folder.join("notes.txt"), b"x").unwrap();
        let ids: Vec<String> = library.list().into_iter().map(|saved| saved.id).collect();
        assert_eq!(ids, ["good"]);
        assert_eq!(library.get("other").unwrap_err(), LibraryError::NotFound);
        assert_eq!(library.get("old").unwrap_err(), LibraryError::NotFound);
    }
}
