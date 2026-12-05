# The vendor Git repository includes millions of historical objects. Fetch the
# pinned release revision without downloading unrelated branch histories.
BB_GIT_SHALLOW = "1"
BB_GIT_SHALLOW_DEPTH = "1"
