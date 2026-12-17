# Testing

Full builds and test runs slow down the user's machine. While working, run only the tests you
need, one heavy command at a time, and rerun only the failures. Save the full lint, test and build
for one check at the end.

Tests that use the real desktop, devices or services are named `live_*` and ignored by default.
By default they only read, or act on things the test created. A test that changes anything else
needs an opt-in environment variable; agents never set it.
