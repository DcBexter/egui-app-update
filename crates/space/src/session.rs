//! What a view works on: reads, searches for duplicates and deletes by way of the program, and keeps the tree right
//! without reading everything again. `space-window` and `space-terminal` show the same session in their own way.

use crate::scan::{self, Drive, Found};
use crate::text::{bytes, count, t};
use crate::tree::{CLOUD, GONE, JUNCTION, Tree};
use crate::{dups, sys};
use files::Way;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// What a person asked for and the program does. Afterwards it calls what stands beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Then [`Session::deleted`], always, also when nothing went.
    Delete { paths: Vec<PathBuf>, way: Way },
    /// End deleting early. What was not begun stays, and [`Session::deleted`] says so all the same.
    StopDelete,
    /// Open a file or folder with the program for it.
    Open(PathBuf),
    /// Show it in the file manager.
    Reveal(PathBuf),
    /// Show the window of the system about it. Only when [`Offers::properties`] says so.
    Properties(PathBuf),
    /// Put this into the clipboard: one path in each line.
    Copy(String),
    /// The sign with this `id` was clicked, see [`Mark`].
    Mark(u64),
    /// Let the person choose a folder, then [`Session::read`].
    PickFolder,
    /// Start again with administrator rights and read this. Only when [`Offers`] says so.
    Elevate(PathBuf),
    /// The settings of the view were changed: keep them.
    Save,
}

/// What the program can do besides. A view leaves out what is not offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    pub properties: bool,
    /// [`Action::Elevate`] beside what could not be read.
    pub elevate: bool,
    /// [`Action::Elevate`] at once when a drive is chosen that needs it. When the person refuses: [`Session::read`].
    pub elevate_first: bool,
}

/// A sign at a folder or file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub path: PathBuf,
    /// What it says, e.g. "Kann gefahrlos weg".
    pub text: String,
    /// Shown beside the sign.
    pub bytes: u64,
    /// The program's own, comes back in [`Action::Mark`].
    pub id: u64,
}

/// What became of one path of [`Action::Delete`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub path: PathBuf,
    pub left: Left,
    /// Why something is left, in one sentence.
    pub why: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// It is gone with all that was in it.
    Nothing,
    /// Perhaps some of what is in it is gone. The folder is read again.
    Some,
    /// Nothing of it was touched.
    All,
}

/// Says for each of these entries why it must stay, or `None` when the person may delete it. Asked on a thread of its own
/// right before the question; nothing is deleted that this refuses.
pub type Stays = Arc<dyn Fn(&Tree, &[u32]) -> Vec<Option<String>> + Send + Sync>;

/// What is to be deleted once the person says yes.
#[derive(Clone, Debug)]
pub struct Question {
    pub way: Way,
    /// The largest first.
    pub ids: Vec<u32>,
    /// What stays, and why.
    pub stays: Vec<(u32, String)>,
    pub files: u64,
    pub bytes: u64,
    /// So much of `bytes` will still be taken up: these files have another name somewhere else.
    pub kept: u64,
    /// So many files and folders a cloud keeps. They go there as well, and from every other device.
    pub cloud: u64,
    /// So many groups of duplicates of which no file would be left.
    pub lost: usize,
}

impl Question {
    /// There is something in it that the person has to read, even when the recycle bin usually goes without asking.
    pub fn is_serious(&self) -> bool {
        !self.stays.is_empty() || self.lost > 0 || self.cloud > 0
    }

    /// What the person should know before saying yes, one line each, and whether it is about losing something.
    pub fn warnings(&self) -> Vec<(String, bool)> {
        let cloud = t(
            "Verschwindet auch in der Cloud und auf anderen Geräten:",
            "Also goes from the cloud and from other devices:",
        );
        let lost = t("Gruppen, von denen keine Datei übrig bleibt:", "Groups of which no file is left:");
        let kept = t("Bleibt belegt, die Dateien stehen noch woanders:", "Stays in use, the files are elsewhere too:");
        let all = [
            (self.cloud > 0, cloud, count(self.cloud), true),
            (self.lost > 0, lost, count(self.lost as u64), true),
            (self.kept > 0, kept, bytes(self.kept), false),
        ];
        all.into_iter().filter(|w| w.0).map(|(_, what, much, bad)| (format!("{what} {much}"), bad)).collect()
    }
}

/// What deleting came to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// One sentence about what went; empty when nothing did.
    pub done: String,
    /// What stayed and why, each with its path.
    pub problems: Vec<(String, PathBuf)>,
}

/// What [`Session::news`] brings.
#[derive(Clone, Debug)]
pub enum News {
    Drives,
    /// There is a tree, and another one than before.
    Read,
    /// The tree is the same, but some entries are `GONE`, new or have another size.
    Changed,
    /// This could not be read. Title and reason.
    Failed(String, String),
    Dups,
    /// [`Session::question`] waits for an answer. An empty list of `ids` only wants to be read.
    Asked,
    Deleted(Report),
    /// This is what [`Session::go_to`] was to find.
    Found(u32),
}

/// A question on its way: the thread looks up what must stay.
type Asking = mpsc::Receiver<Question>;

struct Deleting {
    way: Way,
    /// The entries by their paths.
    ids: HashMap<PathBuf, u32>,
    at: usize,
}

/// Something to be done with the tree as soon as nobody else looks at it.
enum Change {
    Deleted(Vec<Outcome>),
    Replace(u32, Tree),
    Remove(u32),
}

pub struct Session {
    pub drives: Vec<Drive>,
    pub offers: Offers,
    drives_rx: Option<mpsc::Receiver<Vec<Drive>>>,
    tree: Option<Arc<Tree>>,
    by_table: bool,
    note: Option<String>,
    took: Duration,
    admin: bool,
    job: Option<(scan::Job, Option<u32>)>,
    /// Folders of the tree that are read again after this one.
    again: Vec<u32>,
    /// They are read again because something in them could not be deleted, which was said already.
    quiet: bool,
    dups: Option<dups::Job>,
    groups: Option<Vec<dups::Group>>,
    question: Option<Question>,
    asking: Option<Asking>,
    deleting: Option<Deleting>,
    changes: Vec<Change>,
    /// Since when there are any.
    since: Option<Instant>,
    marks: Vec<Mark>,
    /// The entries they are at, and their places in `marks`.
    marked: HashMap<u32, usize>,
    /// The folders above them: what they say together, and the place of the first of them.
    above: HashMap<u32, (u64, usize)>,
    /// What `go_to` waits for.
    wanted: Option<PathBuf>,
    invented: Option<Found>,
    news: Vec<News>,
    stays: Stays,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// So long the tree is waited for before it is copied.
const PATIENCE: Duration = Duration::from_secs(1);

impl Session {
    /// Reads nothing yet, not even which drives there are. `wake` is called from other threads when there may be `news`.
    pub fn new(stays: Stays, wake: impl Fn() + Send + Sync + 'static) -> Session {
        Session {
            drives: Vec::new(),
            offers: Offers::default(),
            drives_rx: None,
            tree: None,
            by_table: false,
            note: None,
            took: Duration::ZERO,
            admin: sys::is_admin(),
            job: None,
            again: Vec::new(),
            quiet: false,
            dups: None,
            groups: None,
            question: None,
            asking: None,
            deleting: None,
            changes: Vec::new(),
            since: None,
            marks: Vec::new(),
            marked: HashMap::new(),
            above: HashMap::new(),
            wanted: None,
            invented: None,
            news: Vec::new(),
            stays,
            wake: Arc::new(wake),
        }
    }

    /// From now on it only shows this and never looks at the computer: for pictures and for trying out.
    pub fn invent(&mut self, drives: Vec<Drive>, tree: Tree, took: Duration) {
        (self.drives, self.took, self.drives_rx) = (drives, took, None);
        self.invented = Some(Found { tree, by_table: false, note: None });
    }

    fn waker(&self) -> impl Fn() + Send + 'static {
        let wake = self.wake.clone();
        move || wake()
    }

    // ---- what there is

    pub fn tree(&self) -> Option<&Arc<Tree>> {
        self.tree.as_ref()
    }

    /// How long reading took, whether it came from the file table, and if not why that did not do although it was tried.
    pub fn how(&self) -> (Duration, bool, Option<&str>) {
        (self.took, self.by_table, self.note.as_deref())
    }

    /// The drive of the tree, when that is a whole one.
    pub fn drive(&self) -> Option<&Drive> {
        let tree = self.tree.as_ref()?;
        self.drives.iter().find(|d| d.path == tree.path)
    }

    /// What is used on the drive, but was found in no folder: what the person may not read.
    pub fn hidden(&self) -> u64 {
        let (Some(tree), Some(drive)) = (&self.tree, self.drive()) else { return 0 };
        let lost = drive.used().saturating_sub(tree.node(tree.root).alloc);
        if self.by_table || self.admin || self.invented.is_some() || lost < drive.total / 100 { 0 } else { lost }
    }

    /// The reading that is going on, and whether all is read or only a part of the tree again.
    pub fn reading(&self) -> Option<(&scan::Job, bool)> {
        self.job.as_ref().map(|(job, into)| (job, into.is_none()))
    }

    pub fn groups(&self) -> Option<&[dups::Group]> {
        self.groups.as_deref()
    }

    /// The search for duplicates that is going on.
    pub fn comparing(&self) -> Option<&dups::Progress> {
        self.dups.as_ref().map(|d| &*d.p)
    }

    /// While something is being deleted: the way, how many are done and how many there are.
    pub fn deleting(&self) -> Option<(Way, usize, usize)> {
        self.deleting.as_ref().map(|d| (d.way, d.at, d.ids.len()))
    }

    /// The program is so far with [`Action::Delete`].
    pub fn deleted_so_far(&mut self, at: usize) {
        if let Some(d) = &mut self.deleting {
            d.at = at.min(d.ids.len());
        }
    }

    /// Reading or deleting is going on: nothing else can be begun with the tree.
    pub fn is_busy(&self) -> bool {
        self.job.is_some() || self.deleting.is_some() || !self.changes.is_empty()
    }

    /// Something is going on whose progress is shown.
    pub fn is_waiting(&self) -> bool {
        self.is_busy() || self.dups.is_some() || self.asking.is_some()
    }

    /// Drives may still answer. Those on the network take up to ten seconds, and nobody waits for them.
    pub fn is_listing(&self) -> bool {
        self.drives_rx.is_some()
    }

    // ---- reading

    /// Asks which drives there are and how full they are.
    pub fn load_drives(&mut self) {
        if self.invented.is_none() {
            self.drives_rx = Some(scan::drives(&self.drives, self.waker()));
        }
    }

    /// Reads a drive or folder. What was there before stays until this is done. Not while something is being deleted.
    pub fn read(&mut self, path: &Path) {
        if self.deleting.is_some() {
            return;
        }
        self.stop();
        if let Some(found) = self.invented.clone() {
            let took = self.took;
            return self.found(found, took);
        }
        // what was read first may be a link by now, and what must stay is only recognized without links
        let path = path.to_str().map_or_else(|| path.into(), scan::tidy);
        self.job = Some((scan::start(path, true, self.waker()), None));
    }

    /// Reads this folder of the tree again, or everything when it is the root. Several one after the other are queued.
    /// Also for a program that has changed something there by itself: a folder that is gone leaves the tree.
    pub fn read_again(&mut self, id: u32) {
        let all = matches!(self.job, Some((_, None)));
        let Some(tree) = self.tree.clone().filter(|_| !all && self.deleting.is_none()) else { return };
        if id == tree.root {
            self.read(&tree.path);
        } else if self.invented.is_none() {
            self.again.push(id);
            self.quiet = false;
            self.next();
        }
    }

    /// Finds this folder or file, which `News::Found` brings. When it is not in the tree, only the folder it must be in is
    /// read again. What lies somewhere else is read instead of the tree.
    pub fn go_to(&mut self, path: &Path) {
        if self.deleting.is_some() {
            return;
        }
        self.wanted = Some(path.into());
        if self.reading().is_some_and(|(job, all)| all && path.starts_with(&job.path)) || self.has_wanted() {
            return;
        }
        let way: Vec<PathBuf> = path.ancestors().skip(1).map(PathBuf::from).collect();
        let tree = self.tree.as_ref().filter(|_| self.invented.is_none());
        let nearest = tree.and_then(|t| {
            // what a link leads to is not in the tree
            t.find(&way).into_iter().flatten().next().filter(|&id| t.node(id).is_dir() && !t.node(id).is(JUNCTION))
        });
        match nearest {
            Some(id) => self.read_again(id),
            None => self.read(if path.is_file() { path.parent().unwrap_or(path) } else { path }),
        }
        // reading forgets what was wanted before
        self.wanted = Some(path.into());
        if self.job.is_none() {
            self.end_wanted();
        }
    }

    /// True when it is in the tree. Then it is told.
    fn has_wanted(&mut self) -> bool {
        let find = |path: &PathBuf| self.tree.as_ref()?.find(std::slice::from_ref(path))[0];
        let Some(id) = self.wanted.as_ref().and_then(find) else { return false };
        self.wanted = None;
        self.news.push(News::Found(id));
        true
    }

    /// Everything that could have it was read again.
    fn end_wanted(&mut self) {
        if self.has_wanted() || self.job.is_some() {
            return;
        }
        if let Some(path) = self.wanted.take() {
            let title = format!("{} {}", path.display(), t("lässt sich nicht zeigen", "cannot be shown"));
            self.news.push(News::Failed(title, crate::text::reason(&ErrorKind::NotFound.into())));
        }
    }

    fn next(&mut self) {
        let Some(tree) = self.tree.as_ref().filter(|_| self.job.is_none()) else { return };
        while let Some(id) = self.again.pop() {
            if !tree.node(id).is(GONE) {
                self.job = Some((scan::start(tree.path_of(id), false, self.waker()), Some(id)));
                return;
            }
        }
    }

    /// Ends the reading that is going on. The tree stays as it was.
    pub fn stop(&mut self) {
        self.again.clear();
        self.wanted = None;
        if let Some((job, _)) = self.job.take() {
            job.p.stop.store(true, Relaxed);
        }
    }

    /// Back to the drives. Not while something is being deleted.
    pub fn close(&mut self) {
        if self.deleting.is_some() {
            return;
        }
        self.stop();
        self.forget();
        self.load_drives();
    }

    fn forget(&mut self) {
        self.stop_dups();
        (self.tree, self.groups, self.question, self.asking) = (None, None, None, None);
        self.changes.clear();
        self.marked.clear();
        self.above.clear();
    }

    fn found(&mut self, found: Found, took: Duration) {
        self.forget();
        (self.took, self.by_table, self.note) = (took, found.by_table, found.note);
        self.tree = Some(Arc::new(found.tree));
        self.find_marks();
        self.load_drives();
        self.news.push(News::Read);
        self.end_wanted();
    }

    // ---- duplicates

    /// Looks for files with the same content, of `least` bytes and more.
    pub fn find_dups(&mut self, least: u64) {
        self.stop_dups();
        self.groups = None;
        if let Some(tree) = &self.tree {
            self.dups = Some(dups::start(tree.clone(), least, self.waker()));
        }
    }

    /// Shows these groups, for invented data.
    pub fn invent_dups(&mut self, groups: Vec<dups::Group>) {
        self.stop_dups();
        self.groups = Some(groups);
        self.news.push(News::Dups);
    }

    pub fn stop_dups(&mut self) {
        if let Some(d) = self.dups.take() {
            d.p.stop.store(true, Relaxed);
        }
    }

    // ---- signs

    /// Puts these signs at their entries, now and in every tree to come. Those before go.
    pub fn set_marks(&mut self, marks: Vec<Mark>) {
        self.marks = marks;
        self.find_marks();
    }

    fn find_marks(&mut self) {
        self.marked.clear();
        self.above.clear();
        let Some(tree) = self.tree.as_ref().filter(|_| !self.marks.is_empty()) else { return };
        let paths: Vec<PathBuf> = self.marks.iter().map(|m| m.path.clone()).collect();
        self.marked = tree.find(&paths).into_iter().enumerate().filter_map(|(i, id)| Some((id?, i))).collect();
        for (&id, &i) in &self.marked {
            // what lies in a folder with a sign is part of what that says
            if tree.up(id).skip(1).any(|a| self.marked.contains_key(&a)) {
                continue;
            }
            for a in tree.up(id).skip(1) {
                let (sum, first) = self.above.entry(a).or_insert((0, i));
                (*sum, *first) = (sum.saturating_add(self.marks[i].bytes), i.min(*first));
            }
        }
    }

    pub fn mark(&self, id: u32) -> Option<&Mark> {
        self.marked.get(&id).map(|&i| &self.marks[i])
    }

    /// The signs somewhere below a folder that has none of its own: what they say, and their bytes together. For a view
    /// that shows the folder without what is in it.
    pub fn marks_below(&self, id: u32) -> Option<(&str, u64)> {
        self.above.get(&id).filter(|_| !self.marked.contains_key(&id)).map(|&(sum, i)| (&*self.marks[i].text, sum))
    }

    // ---- deleting

    /// These entries without those that lie in another one of them, and without what is gone.
    pub fn outermost(tree: &Tree, ids: impl IntoIterator<Item = u32>) -> Vec<u32> {
        let ids: Vec<u32> = ids.into_iter().filter(|&i| !tree.node(i).is(GONE)).collect();
        let dirs: std::collections::HashSet<u32> = ids.iter().copied().filter(|&i| tree.node(i).is_dir()).collect();
        let inside = |i: u32| !dirs.is_empty() && tree.up(i).skip(1).any(|a| dirs.contains(&a));
        ids.into_iter().filter(|&i| !inside(i)).collect()
    }

    /// Prepares the question whether these may go. `News::Asked` tells when it is there.
    pub fn ask(&mut self, ids: Vec<u32>, way: Way) {
        let Some(tree) = self.tree.clone().filter(|_| !self.is_busy() && !ids.is_empty()) else { return };
        let (stays, groups, wake) = (self.stays.clone(), self.groups.clone().unwrap_or_default(), self.waker());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let question = question(&tree, ids, way, &stays, &groups);
            // before anyone hears of it: they want to change the tree
            drop(tree);
            let _ = tx.send(question);
            wake();
        });
        self.asking = Some(rx);
    }

    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref()
    }

    /// The person has answered. With a yes it is `Action::Delete` for the program.
    pub fn answer(&mut self, yes: bool) -> Option<Action> {
        let q = self.question.take().filter(|q| yes && !q.ids.is_empty())?;
        let tree = self.tree.as_ref()?;
        // a folder may have been read again meanwhile
        let there: Vec<u32> = q.ids.into_iter().filter(|&i| !tree.node(i).is(GONE)).collect();
        let paths: Vec<PathBuf> = there.iter().map(|&i| tree.path_of(i)).collect();
        if paths.is_empty() {
            return None;
        }
        let ids = paths.iter().cloned().zip(there).collect();
        self.deleting = Some(Deleting { way: q.way, ids, at: 0 });
        Some(Action::Delete { paths, way: q.way })
    }

    /// What became of [`Action::Delete`]. Paths that are not among these count as not touched.
    pub fn deleted(&mut self, outcomes: Vec<Outcome>) {
        if self.deleting.is_some() {
            self.changes.push(Change::Deleted(outcomes));
            (self.wake)();
        }
    }

    fn apply_deleted(&mut self, outcomes: Vec<Outcome>) {
        let (Some(deleting), Some(tree)) = (self.deleting.take(), self.tree.as_mut()) else { return };
        let tree = Arc::make_mut(tree);
        let (mut gone, mut report) = (Vec::new(), Report::default());
        for o in outcomes {
            let Some(&id) = deleting.ids.get(&o.path) else { continue };
            match o.left {
                Left::Nothing => gone.push(id),
                Left::Some if tree.node(id).is_dir() => self.again.push(id),
                _ => {}
            }
            if o.left != Left::Nothing || o.why.is_some() {
                report.problems.push((o.why.unwrap_or_default(), o.path));
            }
        }
        let whole = tree.node(tree.root).alloc;
        let all = gone.contains(&tree.root);
        if !all {
            tree.remove(&gone);
        }
        if !gone.is_empty() {
            // not what the entries took up: a file that has another name somewhere else still takes it up
            let freed = if all { whole } else { whole - tree.node(tree.root).alloc };
            report.done = freed_note(gone.len() as u64, freed, deleting.way);
        }
        if all {
            // nothing is left to show
            self.again.clear();
            self.close();
        } else {
            self.changed();
        }
        self.news.push(News::Deleted(report));
        self.quiet = true;
        self.next();
    }

    /// The tree is a different one now: everything made from it is made again.
    fn changed(&mut self) {
        let Some(tree) = &self.tree else { return };
        if let Some(g) = &mut self.groups {
            for g in g.iter_mut() {
                g.ids.retain(|&i| !tree.node(i).is(GONE));
            }
            g.retain(|g| g.ids.len() > 1);
        }
        self.find_marks();
        self.load_drives();
        self.news.push(News::Changed);
    }

    // ---- what other threads bring

    /// Takes in what has happened since the last time. To be called before each picture and after each `wake`.
    pub fn news(&mut self) -> Vec<News> {
        match self.drives_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(drives)) => {
                self.drives = drives;
                self.news.push(News::Drives);
                // there may be more waiting
                (self.wake)();
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => self.drives_rx = None,
            _ => {}
        }
        if let Some(read) = self.job.as_ref().and_then(|(job, _)| job.rx.try_recv().ok())
            && let Some((job, into)) = self.job.take()
        {
            self.has_read(job, into, read);
        }
        if let Some(q) = self.asking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            (self.asking, self.question) = (None, Some(q));
            self.news.push(News::Asked);
        }
        if let Some(g) = self.dups.as_ref().and_then(|d| d.rx.try_recv().ok()) {
            (self.dups, self.groups) = (None, Some(g));
            // something may have been deleted while the search ran
            if let (Some(tree), Some(groups)) = (&self.tree, &mut self.groups) {
                groups.iter_mut().for_each(|g| g.ids.retain(|&i| !tree.node(i).is(GONE)));
                groups.retain(|g| g.ids.len() > 1);
            }
            self.news.push(News::Dups);
        }
        self.apply();
        std::mem::take(&mut self.news)
    }

    fn has_read(&mut self, job: scan::Job, into: Option<u32>, (read, took): scan::Read) {
        match (read, into) {
            (Ok(found), None) => return self.found(found, took),
            (Ok(found), Some(id)) => self.changes.push(Change::Replace(id, found.tree)),
            (Err(_), Some(id)) if job.path.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound) => {
                self.changes.push(Change::Remove(id));
            }
            (Err(_), Some(_)) if self.quiet => {}
            (Err(e), _) => {
                self.wanted = None;
                let title = format!("{} {}", job.path.display(), t("lässt sich nicht lesen", "cannot be read"));
                self.news.push(News::Failed(title, e));
            }
        }
        self.next();
    }

    /// A search or a picture that is being made on another thread looks at the tree for a moment longer. Changing it now
    /// would have to copy it, which are hundreds of megabytes for a large drive.
    fn apply(&mut self) {
        if self.changes.is_empty() {
            return;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        let free = self.tree.as_mut().is_none_or(|tree| Arc::get_mut(tree).is_some());
        if !free && since.elapsed() < PATIENCE {
            return;
        }
        self.since = None;
        let read = self.changes.iter().any(|c| !matches!(c, Change::Deleted(_)));
        for change in std::mem::take(&mut self.changes) {
            match change {
                Change::Deleted(outcomes) => self.apply_deleted(outcomes),
                Change::Replace(id, new) => {
                    let Some(tree) = self.tree.as_mut().filter(|t| !t.node(id).is(GONE)) else { continue };
                    if Arc::make_mut(tree).replace(id, new) {
                        self.changed();
                    }
                }
                Change::Remove(id) => {
                    let Some(tree) = self.tree.as_mut() else { continue };
                    Arc::make_mut(tree).remove(&[id]);
                    self.changed();
                }
            }
        }
        if read {
            self.end_wanted();
        }
    }
}

/// Nobody would hear of what the threads find any more.
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
        self.stop_dups();
    }
}

fn question(tree: &Tree, ids: Vec<u32>, way: Way, stays: &Stays, groups: &[dups::Group]) -> Question {
    let ids = Session::outermost(tree, ids);
    let mut why = stays(tree, &ids).into_iter();
    let mut q = Question { way, ids: Vec::new(), stays: Vec::new(), files: 0, bytes: 0, kept: 0, cloud: 0, lost: 0 };
    for id in ids {
        // an answer that is missing is no permission
        match why.next() {
            Some(None) => q.ids.push(id),
            Some(Some(why)) => q.stays.push((id, why)),
            None => q.stays.push((id, String::new())),
        }
    }
    q.ids.sort_by_key(|&i| (std::cmp::Reverse(tree.node(i).alloc), i));
    for &i in &q.ids {
        let n = tree.node(i);
        q.bytes = q.bytes.saturating_add(n.alloc);
        q.files += n.files as u64 + !n.is_dir() as u64;
    }
    let going: std::collections::HashSet<u32> = q.ids.iter().copied().collect();
    let goes = |&i: &u32| tree.up(i).any(|a| going.contains(&a));
    for i in q.ids.iter().flat_map(|&id| tree.below(id)) {
        let n = tree.node(i);
        // a folder that is only in the cloud was not entered: what is in it nobody knows
        q.cloud += (n.is(CLOUD) && tree.kids(i).is_empty()) as u64;
        if n.alloc > 0 && !n.is_dir() && tree.other_names(i).any(|other| !goes(&other)) {
            q.kept = q.kept.saturating_add(n.alloc);
        }
    }
    q.lost = groups.iter().filter(|g| g.ids.iter().all(goes)).count();
    q
}

/// "1,2 GB (3) gelöscht."
fn freed_note(n: u64, freed: u64, way: Way) -> String {
    let what = match way {
        Way::ForGood => t("gelöscht", "deleted"),
        Way::Bin => t(
            "im Papierkorb. Der Platz wird frei, sobald er geleert ist",
            "in the recycle bin. The space is free once you empty it",
        ),
    };
    let many = if n == 1 { String::new() } else { format!(" ({})", count(n)) };
    format!("{}{many} {what}.", bytes(freed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree;
    use crate::tree::tests::{TOP, on_top, sample};

    /// Lets everything through that is not called so.
    fn session(stays: &'static str) -> Session {
        let rule = move |tree: &Tree, ids: &[u32]| {
            ids.iter().map(|&i| (tree.name(i) == stays).then(|| "wird gebraucht".to_string())).collect()
        };
        Session::new(Arc::new(rule), || {})
    }

    /// What happens until nothing is going on any more.
    fn settle(s: &mut Session) -> Vec<News> {
        let since = Instant::now();
        let mut all = s.news();
        while s.is_waiting() || s.is_listing() {
            assert!(since.elapsed().as_secs() < 20);
            std::thread::sleep(Duration::from_millis(2));
            all.extend(s.news());
        }
        all
    }

    fn write(path: PathBuf, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7; bytes]).unwrap();
    }

    #[test]
    fn read_ask_delete_and_go_on_without_reading_everything_again() {
        let dir = tempfile::tempdir().unwrap();
        let dir = scan::tidy(dir.path().to_str().unwrap());
        for (name, bytes) in [("weg/a.bin", 90_000), ("weg/tief/b.bin", 50_000), ("halb/x", 9_000), ("bleibt", 70_000)]
        {
            write(dir.join(name), bytes);
        }
        let mut s = session("bleibt");
        s.set_marks(vec![Mark { path: dir.join("weg"), text: "Kann weg".into(), bytes: 1, id: 7 }]);
        s.read(&dir);
        assert!(s.is_busy() && matches!(settle(&mut s)[..], [News::Read, News::Drives, ..]));
        let tree = s.tree().unwrap().clone();
        let id = |name: &str| tree.find(&[dir.join(name)])[0].unwrap();
        assert_eq!((s.mark(id("weg")).map(|m| m.id), s.mark(id("halb"))), (Some(7), None));

        let all = ["weg", "weg/tief", "weg/tief/b.bin", "halb", "bleibt"].map(id);
        let outer = Session::outermost(&tree, all);
        assert_eq!(outer, [id("weg"), id("halb"), id("bleibt")]);
        s.ask(outer, Way::ForGood);
        assert!(matches!(settle(&mut s)[..], [News::Asked]));
        let q = s.question().unwrap();
        assert_eq!((&q.ids[..], q.files, q.lost), (&[id("weg"), id("halb")][..], 3, 0));
        assert_eq!(q.stays, [(id("bleibt"), "wird gebraucht".into())]);
        assert_eq!(s.answer(false), None);
        assert!(s.question().is_none() && !s.is_busy());

        s.ask(vec![id("weg"), id("halb")], Way::ForGood);
        settle(&mut s);
        let Some(Action::Delete { paths, way: Way::ForGood }) = s.answer(true) else { panic!() };
        assert_eq!((&paths[..], s.deleting()), (&[dir.join("weg"), dir.join("halb")][..], Some((Way::ForGood, 0, 2))));
        // nothing else can begin meanwhile
        s.read(&dir);
        s.close();
        s.read_again(id("weg"));
        assert!(s.reading().is_none() && s.tree().is_some());

        std::fs::remove_dir_all(dir.join("weg")).unwrap();
        std::fs::remove_file(dir.join("halb/x")).unwrap();
        write(dir.join("halb/neu"), 20_000);
        s.deleted(vec![
            Outcome { path: dir.join("weg"), left: Left::Nothing, why: None },
            Outcome { path: dir.join("halb"), left: Left::Some, why: Some("benutzt".into()) },
            Outcome { path: "nie gefragt".into(), left: Left::Nothing, why: None },
        ]);
        // someone still looks at the tree: it is waited for and not copied
        assert!(s.news().is_empty() && s.is_busy());
        let weg = tree.node(id("weg")).alloc;
        let (halb, bleibt) = (id("halb"), id("bleibt"));
        drop(tree);
        let news = settle(&mut s);
        let report = news.iter().find_map(|n| if let News::Deleted(r) = n { Some(r) } else { None }).unwrap();
        assert_eq!(report.done, format!("{} gelöscht.", bytes(weg)));
        assert_eq!(report.problems, [("benutzt".to_string(), dir.join("halb"))]);
        let tree = s.tree().unwrap();
        assert_eq!((tree.kids(tree.root), tree.node(tree.root).files), (&[bleibt, halb][..], 2));
        assert_eq!(tree.name(tree.kids(halb)[0]), "neu");
        assert!(s.marked.is_empty(), "its folder is gone");

        // the folder that was read itself
        s.ask(vec![0], Way::Bin);
        settle(&mut s);
        s.answer(true).unwrap();
        s.deleted(vec![Outcome { path: dir.clone(), left: Left::Nothing, why: None }]);
        let news = settle(&mut s);
        assert!(s.tree().is_none() && !s.drives.is_empty());
        assert!(news.iter().any(|n| matches!(n, News::Deleted(r) if r.done.contains("Papierkorb"))));
        s.read(&dir.join("fehlt"));
        assert!(matches!(&settle(&mut s)[..], [News::Failed(_, why), ..] if why == "Das gibt es nicht (mehr)."));
    }

    #[test]
    fn duplicates_shrink_with_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let dir = scan::tidy(dir.path().to_str().unwrap());
        for (name, bytes) in [("a/1", 9_000), ("a/2", 9_000), ("3", 9_000), ("x", 5_000), ("y", 5_000)] {
            write(dir.join(name), bytes);
        }
        let mut s = session("");
        s.read(&dir);
        settle(&mut s);
        s.find_dups(1);
        assert!(s.comparing().is_some() && matches!(settle(&mut s)[..], [News::Dups]));
        assert_eq!(s.groups().unwrap().iter().map(|g| g.ids.len()).collect::<Vec<_>>(), [3, 2]);
        let find = |s: &Session, names: &[&str]| -> Vec<u32> {
            let paths: Vec<PathBuf> = names.iter().map(|n| dir.join(n)).collect();
            s.tree().unwrap().find(&paths).into_iter().flatten().collect()
        };
        for (names, lost) in [(&["a", "3", "x"][..], 1), (&["a"], 0), (&["x", "y", "a", "3"], 2)] {
            let ids = find(&s, names);
            s.ask(ids, Way::ForGood);
            settle(&mut s);
            assert_eq!(s.question().unwrap().lost, lost, "{names:?}");
        }
        let ids = find(&s, &["a"]);
        s.ask(ids, Way::ForGood);
        settle(&mut s);
        s.answer(true);
        s.deleted(vec![Outcome { path: dir.join("a"), left: Left::Nothing, why: None }]);
        settle(&mut s);
        assert_eq!(s.groups().unwrap().len(), 1);
    }

    /// The program knows of something that came after reading. Only the folder it is in is read again.
    #[test]
    fn going_to_what_is_new() {
        let dir = tempfile::tempdir().unwrap();
        let dir = scan::tidy(dir.path().to_str().unwrap());
        for name in ["a/tief/x", "b/x"] {
            write(dir.join(name), 9_000);
        }
        let mut s = session("");
        s.go_to(&dir.join("a"));
        let name = |s: &Session, news: &[News]| {
            let tree = s.tree().unwrap();
            news.iter().find_map(|n| if let News::Found(id) = n { Some(tree.path_of(*id)) } else { None })
        };
        let news = settle(&mut s);
        assert_eq!((name(&s, &news), &s.tree().unwrap().path), (Some(dir.join("a")), &dir.join("a")));
        s.read(&dir);
        // while it is being read there is nothing more to read
        s.go_to(&dir.join("b/x"));
        let news = settle(&mut s);
        assert_eq!((name(&s, &news), &s.tree().unwrap().path), (Some(dir.join("b/x")), &dir));

        write(dir.join("a/tief/neu/y"), 9_000);
        write(dir.join("b/auch"), 9_000);
        s.go_to(&dir.join("a/tief/neu/y"));
        assert!(!s.reading().unwrap().1);
        let news = settle(&mut s);
        assert_eq!((name(&s, &news), &s.tree().unwrap().path), (Some(dir.join("a/tief/neu/y")), &dir));
        assert_eq!(s.tree().unwrap().node(0).files, 3, "the rest was not read again");
        // what is not there at all is said, and the tree stays
        s.go_to(&dir.join("a/tief/fehlt"));
        let news = settle(&mut s);
        assert!(news.iter().any(|n| matches!(n, News::Failed(what, _) if what.contains("fehlt"))));
        assert_eq!((name(&s, &news), &s.tree().unwrap().path), (None, &dir));
    }

    /// Two names of one file in different folders: deleting one frees nothing.
    #[test]
    fn a_file_with_another_name_elsewhere_stays_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let dir = scan::tidy(dir.path().to_str().unwrap());
        for name in ["a/eins", "b/allein"] {
            write(dir.join(name), 90_000);
        }
        std::fs::hard_link(dir.join("a/eins"), dir.join("b/zwei")).unwrap();
        let mut s = session("");
        s.read(&dir);
        settle(&mut s);
        let ids = s.tree().unwrap().find(&[dir.join("a"), dir.join("b")]);
        let [a, b] = [ids[0].unwrap(), ids[1].unwrap()];
        let one = s.tree().unwrap().node(a).alloc;
        for (ids, kept) in [(vec![b], 0), (vec![a, b], 0), (vec![a], one)] {
            s.ask(ids, Way::ForGood);
            settle(&mut s);
            let q = s.question().unwrap();
            assert_eq!((q.kept, q.warnings().len()), (kept, (kept > 0) as usize));
        }
        s.answer(true);
        s.deleted(vec![Outcome { path: dir.join("a"), left: Left::Nothing, why: None }]);
        let news = settle(&mut s);
        assert!(news.iter().any(|n| matches!(n, News::Deleted(r) if r.done == "0 B gelöscht.")), "{news:?}");
        assert_eq!(s.tree().unwrap().node(0).alloc, 2 * one);
    }

    /// Deleting them here deletes them everywhere, so that is counted wherever they lie.
    #[test]
    fn files_of_a_cloud_are_counted() {
        let mut b = tree::Builder::new(TOP);
        let cloud = b.add(0, "OneDrive", tree::Kind::Folder, 0);
        let far = b.add(cloud, "nur dort", tree::Kind::Folder, 0);
        let film = b.add(cloud, "Hochzeit.mp4", tree::Kind::File(9), 0);
        b.add(cloud, "gewöhnlich", tree::Kind::File(9), 0);
        [cloud, far, film].into_iter().for_each(|id| b.flag(id, CLOUD));
        let mut s = session("");
        s.invent(Vec::new(), b.build(), Duration::ZERO);
        s.read(Path::new(TOP));
        for (ids, cloud) in [(vec![film], 1), (vec![0, film], 2)] {
            s.ask(ids, Way::Bin);
            settle(&mut s);
            let q = s.question().unwrap();
            assert_eq!((q.cloud, q.is_serious(), q.ids.len()), (cloud, true, 1));
        }
    }

    #[test]
    fn folders_know_of_the_signs_below_them() {
        let mark = |path: &str, bytes| Mark { path: on_top(path), text: format!("weg: {path}"), bytes, id: 0 };
        let mut s = session("");
        s.invent(Vec::new(), sample(), Duration::ZERO);
        s.set_marks(vec![mark("a/sub/y.txt", 5), mark("a/sub", 7), mark("b.bin", 20)]);
        s.read(Path::new(TOP));
        // what lies in the marked folder does not count twice
        assert_eq!(
            [0, 1, 4, 2].map(|i| s.marks_below(i)),
            [Some(("weg: a/sub", 27)), Some(("weg: a/sub", 7)), None, None]
        );
    }

    /// The program did something by itself, perhaps in another of its pages.
    #[test]
    fn folders_that_changed_outside() {
        let dir = tempfile::tempdir().unwrap();
        let dir = scan::tidy(dir.path().to_str().unwrap());
        for name in ["a/x", "b/x", "c/x"] {
            write(dir.join(name), 9_000);
        }
        let mut s = session("");
        s.read(&dir);
        settle(&mut s);
        std::fs::remove_dir_all(dir.join("a")).unwrap();
        std::fs::remove_file(dir.join("b/x")).unwrap();
        write(dir.join("c/neu"), 9_000);
        let tree = s.tree().unwrap().clone();
        let ids: Vec<u32> = tree.find(&["a", "b", "c"].map(|n| dir.join(n))).into_iter().flatten().collect();
        drop(tree);
        ids.iter().for_each(|&id| s.read_again(id));
        assert!(!settle(&mut s).iter().any(|n| matches!(n, News::Failed(..))));
        let tree = s.tree().unwrap();
        assert_eq!((tree.node(0).files, tree.node(0).dirs, tree.node(ids[0]).is(GONE)), (2, 2, true));
    }

    #[test]
    fn invented_data_never_touches_the_computer() {
        let mut s = session("");
        let drive = Drive { path: TOP.into(), total: 100, free: 40, ..Default::default() };
        s.invent(vec![drive.clone()], sample(), Duration::from_secs(2));
        s.load_drives();
        s.read(&on_top("egal"));
        assert!(!s.is_waiting() && matches!(s.news()[..], [News::Read]));
        assert_eq!((s.drive(), s.hidden(), s.how().0.as_secs()), (Some(&drive), 0, 2));
    }

    /// A program that forgets an entry in its answer gives no permission.
    #[test]
    fn without_an_answer_it_stays() {
        let mut s = Session::new(Arc::new(|_, _| vec![None]), || {});
        s.invent(Vec::new(), sample(), Duration::ZERO);
        s.read(Path::new(TOP));
        s.ask(vec![1, 2], Way::Bin);
        settle(&mut s);
        let q = s.question().unwrap();
        assert_eq!((&q.ids[..], q.stays.len()), (&[1][..], 1));
    }
}
