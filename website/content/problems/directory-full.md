+++
title = "directory-full"
template = "problem.html"
[extra]
status = 507
problem_title = "The tenant's directory takes no more files"
+++

## When

Since 0.6.3. A store (`POST /vcons`), a replace (`PUT /vcons/{uuid}`) or an erasure (`POST /vcons/{uuid}/erase-party`) had to write a file, and the file system refused another name in the tenant's `objects/` directory although it has free space. An ext4 file system made without the `large_dir` feature does so once the directory's index is full (see [the directory limit of ext4](@/docs/scale.md#the-directory-limit-of-ext4)). Nothing was kept: no version, no file, and nothing added to the tenant's usage. A disk that is full is answered [`internal`](@/problems/internal.md) instead.

## What to do

Sending the request again does not help until the operator has acted. What is stored can still be read, listed and deleted. The operator can purge versions that are due, move the objects to [an S3 bucket](@/docs/s3-storage.md), or move the data directory to a file system with `large_dir`: see [directory-full](@/docs/troubleshooting.md#directory-full).
