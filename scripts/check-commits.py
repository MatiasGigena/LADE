#!/usr/bin/env python3
"""Check commit subjects: Conventional Commits with a scope, lower case.

  check-commits.py --file .git/COMMIT_EDITMSG   (commit-msg hook)
  check-commits.py <base>..<head>               (CI; merge commits are skipped)
"""
import re
import subprocess
import sys

SUBJECT = re.compile(r'^(?:feat|fix|test|refactor|docs|chore|perf|build|ci|style|revert)\([a-z0-9][a-z0-9-]*\)!?: [a-z0-9`]')


def problem(subject):
    return None if SUBJECT.match(subject) else f'not "type(scope): lower-case imperative summary": {subject!r}'


def message_subject(message):
    """The subject git will keep: it strips comments and leading blank lines after the hook runs."""
    return next((line for line in message.splitlines() if line.strip() and not line.startswith('#')), '')


if sys.argv[1:2] == ['--self-test']:
    good = ['fix(worker): bound streamed text', 'feat(history)!: paginate drafts', 'docs(agents): shrink `AGENTS.md`',
            'fix(git): a rename keeps its review']
    bad = ['fix: no scope', 'Fix(worker): upper case type', 'fix(worker): Capitalised summary', 'wip', 'feat(Worker): scope case']
    assert all(problem(s) is None for s in good), good
    assert all(problem(s) for s in bad), bad
    assert message_subject('\n# comment\n \nfix(git): summary\n\nbody\n') == 'fix(git): summary'
    print(f'{len(good) + len(bad)} commit subject cases passed')
elif sys.argv[1:2] == ['--file']:
    subject = message_subject(open(sys.argv[2]).read())
    if subject.startswith(('fixup! ', 'squash! ', 'amend! ', 'Merge ')):
        sys.exit(0)
    if error := problem(subject):
        raise SystemExit(error)
else:
    log = subprocess.check_output(['git', 'log', '--no-merges', '--format=%h %s', sys.argv[1]], text=True)
    errors = [f'{line[:line.index(" ")]}: {error}' for line in log.splitlines()
              if (error := problem(line[line.index(' ') + 1:]))]
    if errors:
        raise SystemExit('\n'.join(errors))
    print(f'{len(log.splitlines())} commit subject(s) ok')
