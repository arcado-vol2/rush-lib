use std::{fs::{self, read}, io, path::{Component, Path, PathBuf}};

use crate::{content::{ContentEntry, DirEntry}};
use crate::resources::{FILE_EXTENSIONS, IMG_EXTENSIONS, Resources};

#[derive(Debug, PartialEq, Eq)]
pub enum ImgExt {
    Jpg,
    Png,
    Bmp,
    Webp
}



impl ImgExt {
    pub(crate) fn to_str(&self) -> &str {
        match self {

            ImgExt::Jpg => ".jpg",
            ImgExt::Png => ".png",
            ImgExt::Bmp => ".bmp",
            ImgExt::Webp => ".webp",
        }
    }

    pub(crate) fn from_local_path(path: &str) -> Result<Self, ()> {
        let Some((_, ext)) = path.rsplit_once('.') else {
            return Err(());
        };
        if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
            Ok(Self::Jpg)
        } else if ext.eq_ignore_ascii_case("png") {
            Ok(Self::Png)
        } else if ext.eq_ignore_ascii_case("bmp") {
            Ok(Self::Bmp)
        } else if ext.eq_ignore_ascii_case("webp") {
            Ok(Self::Webp)
        } else {
            Err(())
        }
    }
}




#[derive(Debug, Clone, PartialEq)]
pub enum ProjectWarning {
    FileNameCollision(String),
    UnknownContentPath(String),
    DuplicateContent(String),
    /// the file is not in the single output: it is missing from the table of contents
    NotInContent(String),
    ImageNotReadable{name: String, why: String},
    ImageCollision(String),
}


#[derive(Debug, PartialEq, Eq)]
pub (crate) struct ImageData {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes: Vec<u8>,
    pub(crate) extension: ImgExt,
}


#[derive(Debug, Default, PartialEq)]
pub struct Project {
    pub(crate) resources: Resources,
    pub(crate) content: Vec<ContentEntry>,
    pub(crate) dirs: Vec<DirEntry>,
    pub(crate) images: Vec<ImageData>
}

impl Project {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_file(&mut self, key: &str, path: &str, text: String) -> Result<(), ProjectWarning> {
        self.resources.files.insert(key, path, text).map_err(ProjectWarning::FileNameCollision)
    }

    pub fn add_image_from_file(&mut self, key: &str, local: &str, global: &Path, size: (u32, u32)) -> Result<(), ProjectWarning> {
        let extension = ImgExt::from_local_path(local).map_err(|_| ProjectWarning::ImageNotReadable {
            name: key.to_string(),
            why: "Unsupported extension".to_string(),
        })?;
        let bytes = read(global).map_err(|e| ProjectWarning::ImageNotReadable {
            name: key.to_string(),
            why: e.to_string(),
        })?;
        self.push_image(key, local, ImageData {
            width: size.0,
            height: size.1,
            bytes,
            extension,
        })
    }

    pub fn add_image(&mut self, key: &str, bytes: Vec<u8>, size: (u32, u32), ext: ImgExt) -> Result<(), ProjectWarning> {
        let path = format!("img/{key}{}", ext.to_str());
        self.push_image(key, &path, ImageData {
            width: size.0,
            height: size.1,
            bytes,
            extension: ext,
        })
    }

    fn push_image(&mut self, key: &str, local: &str, data: ImageData) -> Result<(), ProjectWarning> {
        self.resources.images.insert(key, local, self.images.len()).map_err(ProjectWarning::ImageCollision)?;
        self.images.push(data);
        Ok(())
    }

    pub fn add_content(&mut self, name: String, key: String) {
        self.content.push(ContentEntry { name, key });
    }

    /// `key` - dir path from source root
    pub fn add_dir(&mut self, name: String, key: String) {
        self.dirs.push(DirEntry { name, key: DirEntry::normalize(&key) });
    }

    pub fn images(&self) -> impl Iterator<Item = &str> + '_ {
        self.resources.images.local_paths()
    }

     /// `exclude` - a folder inside `root` that holds no sources, for example the output
    pub fn index_dir_common(root: &Path, exclude: Option<&Path>) -> io::Result<(Project, Vec<ProjectWarning>)> {
        let mut collected = Collected::default();
        walk(root, exclude, &mut collected)?;

        let mut project = Project::new();
        let mut warns = Vec::new();
        for (key, local, global) in keyed(root, collected.images)? {
            if let Some(size) = imagesize::size(&global).ok().map(|s| (s.width as u32, s.height as u32)) {
                if let Err(w) = project.add_image_from_file(&key, &local, &global, size) {
                    warns.push(w);
                }
            } else {
                warns.push(ProjectWarning::ImageNotReadable { name: key, why: "Can't get image size".to_string() });
            }
        }
        for (key, local, global) in keyed(root, collected.files)? {
            let text = fs::read_to_string(&global)?;
            if let Err(w) = project.add_file(&key, &local, text) {
                warns.push(w);
            }
        }
        Ok((project, warns))
    }
}

#[derive(Default)]
struct Collected {
    images: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

fn keyed(root: &Path, mut paths: Vec<PathBuf>) -> io::Result<Vec<(String, String, PathBuf)>> {
    paths.sort();

    let names: Vec<(String, String)> = {
        let segs: Vec<Vec<&str>> = paths
            .iter()
            .map(|p| split_to_path_segs(root, p))
            .collect::<io::Result<_>>()?;
        let common = common_dir_prefix(&segs);
        segs.iter().map(|s| (segs_to_key(&s[common..]), s.join("/"))).collect()
    };
    Ok(names.into_iter().zip(paths).map(|((key, local), global)| (key, local, global)).collect())
}

fn walk(dir: &Path, exclude: Option<&Path>, out: &mut Collected) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let ft = entry.file_type()?;

        if ft.is_dir() {
            if exclude != Some(path.as_path()) {
                walk(&path, exclude, out)?;
            }
            continue;
        }
        if !ft.is_file() {
            continue;
        }

        let Some(ext) = path.extension() else { continue };
        if IMG_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
            out.images.push(path);
        } else if FILE_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)) {
            out.files.push(path);
        }
    }
    Ok(())
}

fn split_to_path_segs<'a>(root: &Path, path: &'a Path) -> io::Result<Vec<&'a str>> {
    let rel = path.strip_prefix(root).expect("path in root");
    rel.components().map(|c| match c {
        Component::Normal(s) => s.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Name {} is not UTF-8", path.display()),
            )
        }),
        _ => unreachable!("must be only normal components after strip"),
    }).collect()
}

fn common_dir_prefix(all: &[Vec<&str>]) -> usize {
    let Some((first, rest)) = all.split_first() else { return 0 };
    let mut n = first.len() - 1;
    for s in rest {
        let dirs = &s[..s.len() - 1];
        n = first[..n].iter().zip(dirs).take_while(|(a, b)| a == b).count();
        if n == 0 { break; }
    }
    n
}

fn segs_to_key(segs: &[&str]) -> String {
    let (last, dirs) = segs.split_last().expect("file has a name");
    let stem = Path::new(last).file_stem().and_then(|s| s.to_str()).unwrap_or(last);
    let mut key = dirs.join("/");
    if !key.is_empty() {
        key.push('/');
    }
    key.push_str(stem);
    key
}