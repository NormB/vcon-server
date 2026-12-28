+++
title = "directory-full"
template = "problem.html"
[extra]
status = 507
problem_title = "The tenant's directory takes no more files"
areas = ["store", "server"]
no_example = "This page has no example. The answer needs a file system whose directory can hold no more names, which takes many millions of files."
+++

## What happened {#when}

The server could not make another file for this [tenant](@/docs/glossary.md#tenant), although the disk has free
space. Some file systems can hold only so many names in one directory; `ext4` is one,
unless it was made with the option `large_dir`. Nothing was stored. What is there
already can still be read and deleted.

## What to do {#what-to-do}

This is for the operator of the server.

1. Make sure that it is not a full disk. The first number is the free space, and the
   second is how many more files the disk can hold. Neither may be near 0:

   ```sh
   df -h --output=avail /var/lib/vcon-server | tail -n 1
   df --output=iavail /var/lib/vcon-server | tail -n 1
   ```

   ```text
   <free space>
   <free files>
   ```

2. See whether the kernel says so. With this fault it prints a line with
   `index full`:

   ```sh
   sudo journalctl -k | grep 'index full' || echo "no such line"
   ```

   ```text
   no such line
   ```

3. Move the objects to [an S3 bucket](@/docs/s3-storage.md#move-objects-stored-in-the-data-directory),
   or copy the data directory to an `ext4` that was made with `large_dir`.
   [Directory full](@/docs/troubleshooting.md#directory-full) has the steps.

## Can I send the request again?

Yes, and you must, after the operator has repaired it: what was refused is not kept
anywhere. Before that the answer stays the same.

## Related

- [`internal`](@/problems/internal.md): the answer when the disk itself is full.
- [The directory limit of ext4](@/docs/scale.md#the-directory-limit-of-ext4)
