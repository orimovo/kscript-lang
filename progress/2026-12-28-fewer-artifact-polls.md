# Fewer artifact polls in CI

- Jobs failed with "Artifact lookup failed: API rate limit exceeded for installation". Twenty Scurry workers asked every 10 seconds and each `wait-artifacts` job started at every 6. Workflows now set 45 and 30 seconds. No check changed. A job can notice its artifact up to that much later.
- In orimovo/scurry: `scurry.py wait` polls at a fixed interval and gives up after three errors. It should back off as `wait_artifacts.py` does, and wait for the limit's reset instead of counting it as an error.
