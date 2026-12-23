# The files are built and laid out by scripts/build-packages.sh, which also works out what they need.
# This only puts them into a package.

# The same input gives the same package.
%global _buildhost reproducible
%global use_source_date_epoch_as_buildtime 1
%global clamp_mtime_to_source_date_epoch 1
%global build_mtime_policy clamp_to_source_date_epoch
%global _build_id_links none
%global __os_install_post %{nil}
%global debug_package %{nil}

Name: reclaimfs
Version: %{package_version}
Release: 1
Summary: Understand where your storage goes
License: MIT OR Apache-2.0
URL: https://github.com/ayushchandrapatel7051/ReclaimFS
AutoReqProv: no
Provides: reclaimfs = %{package_version}-1
Recommends: git
%{lua:
for line in io.lines(rpm.expand("%{requires_file}")) do
  print("Requires: " .. line .. "\n")
end
}

%description
ReclaimFS shows where disk space went and what can be recovered. It measures
folders, finds large files and files with the same content, recognises projects
with what can be built or downloaded again, and says what has grown.

It works offline. Cleaning up moves things to the trash, after a preview that
you approve. The package holds the desktop app and the command "reclaimfs".

%install
cp -a '%{staged}/.' '%{buildroot}/'

%files -f %{files_file}
