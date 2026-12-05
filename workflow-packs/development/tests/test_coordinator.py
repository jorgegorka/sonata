import contextlib
import copy
import fcntl
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1] / 'skills/dev-delivery/scripts'
sys.path.insert(0, str(SCRIPTS))
import coordinator as c
import publication as p


def catalog():
    bots = [{'id': 'writer', 'handle': 'dev-writer', 'provider': 'codex', 'model': None, 'config_version': 1},
            {'id': 'review', 'handle': 'dev-reviewer', 'provider': 'claude', 'model': None, 'config_version': 1}]
    return {'bots': bots, 'workflows': [{'name': name, 'start': stage, 'steps': [{'id': stage, 'bot_id': 'writer' if stage in c.WRITERS else 'review',
            'automatic_child_review': False, 'arrows': [{'to': 'done', 'outcome': None}]}]} for stage, name in c.STAGES.items()]}


def task(scope, n, state):
    return {'spec': {'key': c.review_key(scope, n)}, 'state': state}


def user_git(repo, *args):
    """Git as the user runs it in their own checkout of a temporary repository."""
    identity = ['-c', 'user.name=Test', '-c', 'user.email=test@example.com', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=/dev/null']
    return subprocess.run(['git', '-C', str(repo), *identity, *args], check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout


class Crash(BaseException):
    """The process dies; nothing in the helper may catch this."""


class Engine:
    """In-memory `sbot orchestration`: applies each operation key once; `fail(args)` returns an error to raise."""
    def __init__(self, fail=None):
        self.tasks, self.revision, self.applied, self.fail, self.calls = [], 1, set(), fail, []

    def __call__(self, args, body=None):
        self.calls.append(args)
        error = self.fail and self.fail(args)
        if error: raise error
        if args[0] == 'catalog': return catalog()
        if args[0] == 'lookup': return {'applied': args[2] in self.applied, 'engine_instance': 'one'}
        if args[0] in ('start', 'update'):
            key = args[args.index('--key') + 1]
            operation = f'start:{key}' if args[0] == 'start' else f'update:{args[1]}:{key}'
            if operation not in self.applied:
                self.applied.add(operation)
                for item in body.get('tasks', []) + body.get('add', []) + body.get('replace', []):
                    inputs = [{'path': f, 'sha256': c.digest(Path(f).read_bytes())} for f in item['files']]
                    saved = {'spec': copy.deepcopy(item), 'state': 'pending', 'inputs': inputs}
                    self.tasks = [t for t in self.tasks if t['spec']['key'] != item['key']] + [saved]
                self.revision += 1
        return {'id': 'run', 'tasks': copy.deepcopy(self.tasks), 'executions': [], 'revision': self.revision}


def dispatcher(tmp):
    """A created batch with one approved spec, ready for its first implementation dispatch."""
    co = c.Coordinator(Path(tmp) / 'batch' / 'state.json')
    spec = Path(tmp) / 'notes.md'; spec.write_text('## Acceptance Criteria\n- **R1:** works\n')
    config = {'batch_id': 'batch', 'title': 'Notes', 'goal': 'Ship notes', 'branch': 'feature', 'evidence_dir': str(Path(tmp) / 'evidence'),
              'test_environment': 'local', 'output_paths': [], 'publication': None}
    candidate = {'repository': '/repo', 'worktree': '/tree', 'branch': 'feature', 'base_sha': 'a'*40, 'head_sha': 'a'*40, 'dirty': False}
    co.state = {'config': config, 'repository': '/repo', 'worktree': '/tree', 'head_sha': 'a'*40,
                'approvals': {}, 'contexts': {}, 'orchestration_id': None}
    co.save()
    co.identity = lambda **_: candidate
    co.specs = lambda ids, approved: [{'id': i, 'file': str(spec), 'sha256': c.digest(spec.read_bytes()), 'requirements': ['R1']} for i in ids]
    request = {'stage': 'implement_change', 'key': 'impl', 'title': 'Implement notes', 'instructions': 'Build it.',
               'acceptance_criteria': ['notes:R1 passes'], 'specs': ['notes'], 'requirements': ['notes:R1']}
    return co, request


def resumed(co):
    """The same batch in a new helper process."""
    again = c.Coordinator(co.path)
    again.identity, again.specs = co.identity, co.specs
    return again


def cli(*argv):
    """Run the helper's command line; returns (exit code, printed JSON)."""
    out, err = io.StringIO(), io.StringIO()
    with patch.object(sys, 'argv', ['coordinator.py', *map(str, argv)]), contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = c.main()
    return code, json.loads(out.getvalue() or err.getvalue())


class Errors(unittest.TestCase):
    def created(self, tmp):
        state = Path(tmp) / 'state.json'
        c.atomic(state, {'version': 1, 'created': True, 'orchestration_id': 'run', 'head_sha': 'a'*40,
                         'contexts': {'ghost': {'stage': 'implement_change', 'executor': catalog()['bots'][0]}}})
        return state

    def test_unknown_task_keys_name_the_key_and_how_to_list_tasks(self):
        engine = lambda args, body=None: catalog() if args[0] == 'catalog' else {'id': 'run', 'tasks': [], 'executions': [], 'revision': 1}
        for key in ['missing', 'ghost']:
            commands = [['verify', key], ['accept', key, '--explanation', 'x'], ['reject', key, '--explanation', 'x'],
                        ['adopt-head', key, '--reference', 'x']]
            for command in commands:
                with self.subTest(command=command), tempfile.TemporaryDirectory() as tmp, patch.object(c, 'bridge', side_effect=engine):
                    code, result = cli('--state', self.created(tmp), *command)
                    self.assertEqual((code, result['reason']), (2, f"No task with key '{key}' in this batch; run inspect to list tasks."))

    def test_lock_contention_says_another_command_is_running(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = self.created(tmp)
            with state.with_suffix('.lock').open('w') as held:
                fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
                code, result = cli('--state', state, 'inspect')
            self.assertEqual(code, 2)
            self.assertEqual(result['reason'], 'Another coordinator command is running for this batch. Wait for it to finish, then retry.')

    def test_errors_without_a_message_still_report_a_reason(self):
        for error in [StopIteration(), c.Blocked(''), KeyError()]:
            with self.subTest(error=type(error).__name__), tempfile.TemporaryDirectory() as tmp:
                with patch.object(c.Coordinator, 'inspect', side_effect=error):
                    code, result = cli('--state', self.created(tmp), 'inspect')
                self.assertEqual(code, 2)
                self.assertIn(type(error).__name__, result['reason'])

    def test_init_tracking_failure_returns_the_ready_batch_and_rerunning_init_retries_only_tracking(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp).resolve(); repo = tmp / 'repo'
            isolated = {'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_NOSYSTEM': '1', 'GIT_AUTHOR_NAME': 'T', 'GIT_AUTHOR_EMAIL': 't@example.com',
                        'GIT_COMMITTER_NAME': 'T', 'GIT_COMMITTER_EMAIL': 't@example.com'}
            config = {'batch_id': 'notes', 'title': 'Notes', 'goal': 'Ship', 'repository': str(repo), 'worktree': str(tmp / 'tree'),
                      'branch': 'feature/notes', 'evidence_dir': str(tmp / 'evidence'), 'test_environment': 'local',
                      'output_paths': [str(tmp / 'out')], 'commit_authorized': True}
            tracking = {'error': c.Blocked('Sonata is not running')}
            def engine(args, body=None):
                if args[0] == 'track' and tracking['error']: raise tracking['error']
                return catalog() if args[0] == 'catalog' else {}
            with patch.dict(os.environ, isolated), patch.object(c, 'bridge', side_effect=engine) as bridge:
                for args in [['init', '-q', str(repo)], ['-C', str(repo), 'commit', '-q', '--allow-empty', '-m', 'base']]:
                    subprocess.run(['git', *args], check=True)
                state = tmp / 'batch' / 'state.json'
                result = c.Coordinator(state).init(config)
                self.assertIn('Sonata is not running', result['dashboard_tracking_error'])
                self.assertIn('project Overview', result['dashboard_tracking_error'])
                self.assertIn('same init', result['dashboard_tracking_error'])
                self.assertTrue(result['state']['created'])
                saved = state.read_bytes()
                tracking['error'] = None; bridge.reset_mock()
                again = c.Coordinator(state).init(config)
                self.assertNotIn('dashboard_tracking_error', again)
                self.assertEqual(state.read_bytes(), saved)
                self.assertEqual([call.args[0][0] for call in bridge.call_args_list], ['track', 'catalog'])


class Guards(unittest.TestCase):
    def test_initialization_registers_the_same_state_for_project_overview_on_resume(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            config = {'evidence_dir': str(Path(tmp) / 'evidence')}
            co.state = {'config': config, 'created': True}
            with patch.object(c, 'bridge', return_value={}) as bridge, patch.object(co, 'inspect', return_value={'ok': True}):
                self.assertEqual(co.init(config), {'ok': True})
                bridge.assert_called_once_with(['track', '--state', str(co.path)])
            self.assertEqual(co.state, {'config': config, 'created': True})

    def test_restart_and_failed_cancelled_rounds_count_without_duplicate_dispatch(self):
        scope = 'batch:task:original'
        history = [task(scope, 1, 'failed'), task(scope, 2, 'cancelled'), task(scope, 3, 'awaiting_review')]
        key, n, existing = c.review_slot(history, scope, history[1]['spec']['key'])
        self.assertEqual((key, n, existing), (history[2]['spec']['key'], 3, history[2]))
        history[2]['state'] = 'succeeded'
        with self.assertRaisesRegex(c.Blocked, 'exhausted'):
            c.review_slot(history, scope, key)
        self.assertEqual(c.review_slot(history, scope)[2], history[0])
        with self.assertRaises(c.Blocked): c.review_slot(history, 'different', key)

    def test_runtime_models_names_and_automatic_acceptance(self):
        data = catalog()
        c.catalog_checks(data)
        for mutate in [lambda d: d['workflows'].pop(),
                       lambda d: d['bots'][1].update(provider='codex'),
                       lambda d: d['bots'][1].update(provider='cursor', model=None),
                       lambda d: d['workflows'][0]['steps'][0].update(automatic_child_review=True),
                       lambda d: d['workflows'][0]['steps'][0]['arrows'][0].update(outcome='Approved')]:
            changed = copy.deepcopy(data); mutate(changed)
            with self.assertRaises(c.Blocked): c.catalog_checks(changed)

    def test_final_verification_must_use_a_different_vendor_than_the_implementer(self):
        data = catalog()
        data['bots'].append({'id': 'qa', 'handle': 'dev-qa', 'provider': 'grok', 'model': None, 'config_version': 1})
        next(w for w in data['workflows'] if w['name'] == c.STAGES['verify_completion'])['steps'][0]['bot_id'] = 'qa'
        self.assertEqual(c.catalog_checks(data)['verify_completion']['handle'], 'dev-qa')
        data['bots'][-1]['provider'] = 'codex'
        with self.assertRaises(c.Blocked) as caught: c.catalog_checks(data)
        message = str(caught.exception)
        for text in ['dev-writer (codex, model none)', 'dev-qa (codex, model none)', 'both openai', 'Dev: Verify completion',
                     'Writer and reviewers must use different vendors', "Change the reviewer's provider", 'vendor/model']:
            self.assertIn(text, message)
        self.assertNotIn('dev-reviewer', message)

    def test_unidentified_vendor_says_how_to_configure_the_bot(self):
        data = catalog(); data['bots'][1].update(provider='opencode', model='random-o1-alias')
        with self.assertRaises(c.Blocked) as caught: c.catalog_checks(data)
        message = str(caught.exception)
        for text in ['dev-reviewer (opencode, model random-o1-alias)', 'Cannot identify', 'vendor/model', 'anthropic/']:
            self.assertIn(text, message)

    def test_uncertain_engine_operation_replays_exact_revision_body_and_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'orchestration_id': 'run'}
            args = ['update', 'run', '--revision', '3', '--key', 'stable']
            body = {'add': [{'key': 'child'}]}
            with patch.object(c, 'bridge', side_effect=[c.Blocked('connection lost'), {'engine_instance':'two'}]):
                with self.assertRaises(c.Blocked): co.mutate(args, body)
            resumed = c.Coordinator(co.path)
            self.assertEqual(resumed.state['pending']['uncertain_observed_instance'], 'two')
            with patch.object(c, 'bridge', return_value={'id': 'run'}) as bridge:
                resumed.recover()
                bridge.assert_called_once_with(args, body)
            self.assertNotIn('pending', c.read(co.path))

    def test_spec_changes_invalidate_approval(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve() / 'tree'; spec = tree / '.sonata/specs/notes.md'
            spec.parent.mkdir(parents=True); spec.write_text('## Acceptance Criteria\n- **R1:** accepted\n- **R2a:** suffix ID\n## Boundaries\nR9 is not a requirement')
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'worktree': str(tree), 'approvals': {'notes': {'sha256': c.digest(spec.read_bytes())}}}
            with patch.object(c, 'git', side_effect=lambda *_: spec.read_bytes()):
                self.assertEqual(co.specs(['notes'], True)[0]['requirements'], ['R1', 'R2a'])
                spec.write_text('## Acceptance Criteria\n- **R1:** changed')
                with self.assertRaisesRegex(c.Blocked, 'approval|unapproved'): co.specs(['notes'], True)

    def test_requirement_ids_agree_with_the_shared_fixture(self):
        cases = json.loads(Path(__file__).with_name('spec_requirements.json').read_text())
        for case in cases:
            with self.subTest(case['name']):
                if case.get('error'):
                    with self.assertRaises(c.Blocked): c.requirement_ids(case['spec'])
                else:
                    self.assertEqual(c.requirement_ids(case['spec']), case['requirements'])

    def test_specs_refuse_noncanonical_requirements_instead_of_a_partial_set(self):
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp).resolve() / 'tree'; spec = tree / '.sonata/specs/notes.md'
            spec.parent.mkdir(parents=True); spec.write_text('## Acceptance Criteria\n- **R1:** kept\n- **R2**: silently dropped before\n')
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'worktree': str(tree), 'approvals': {}}
            with patch.object(c, 'git', side_effect=lambda *_: spec.read_bytes()):
                with self.assertRaises(c.Blocked) as caught: co.specs(['notes'], False)
            for text in ['notes', '- **R2**: silently dropped before', '- **R1:** ...']: self.assertIn(text, str(caught.exception))
            spec.write_text('## Acceptance criteria\n- **R1:** kept\n')
            with patch.object(c, 'git', side_effect=lambda *_: spec.read_bytes()):
                with self.assertRaisesRegex(c.Blocked, 'exact heading'): co.specs(['notes'], False)

    def batch(self, tmp):
        """A real batch: the user's checkout with one commit, and the batch worktree that init makes."""
        root = Path(tmp).resolve()
        repo = root / 'checkout'; repo.mkdir()
        user_git(repo, 'init', '-q')
        (repo / 'app.txt').write_text('first\n')
        user_git(repo, 'add', 'app.txt'); user_git(repo, 'commit', '-q', '-m', 'first')
        config = {'batch_id': 'batch', 'title': 'Notes', 'repository': str(repo), 'worktree': str(root / 'tree'), 'branch': 'feature',
                  'evidence_dir': str(root / 'evidence'), 'test_environment': 'local', 'output_paths': [], 'commit_authorized': True}
        co = c.Coordinator(root / 'state' / 'state.json')
        with patch.object(c, 'bridge', side_effect=lambda args, body=None: catalog() if args[0] == 'catalog' else {}):
            co.init(config)
        return co, config, repo

    def test_original_checkout_may_change_freely_during_a_batch(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, _, repo = self.batch(tmp)
            base = co.state['base_sha']
            (repo / 'later.txt').write_text('the user commits\n')
            user_git(repo, 'add', 'later.txt'); user_git(repo, 'commit', '-q', '-m', 'user work')
            user_git(repo, 'checkout', '-q', '-b', 'elsewhere')
            (repo / 'app.txt').write_text('saved by a formatter\n')
            (repo / 'scratch.txt').write_text('new and untracked\n')
            self.assertNotEqual(user_git(repo, 'rev-parse', 'HEAD').decode().strip(), base)
            calls, real = [], c.git
            def spy(path, *args):
                calls.append((Path(path), args))
                return real(path, *args)
            with patch.object(c, 'git', side_effect=spy):
                candidate = c.Coordinator(co.path).identity()
            self.assertEqual((candidate['branch'], candidate['head_sha']), ('feature', base))
            in_checkout = [args for path, args in calls if path == repo]
            self.assertLessEqual({args[0] for args in in_checkout}, {'rev-parse'}, f"Listed the original checkout: {in_checkout}")
            self.assertEqual((repo / 'app.txt').read_text(), 'saved by a formatter\n')
            self.assertTrue((repo / 'scratch.txt').exists())

    def test_old_state_with_a_checkout_baseline_still_loads_and_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, config, _ = self.batch(tmp)
            old = c.read(co.path)
            old['baseline'] = {'head': 'f'*40, 'index': 'e'*64, 'files': {'app.txt': ['file', 'd'*64, 0o644]}}
            c.atomic(co.path, old)
            again = c.Coordinator(co.path)
            self.assertEqual(again.identity()['head_sha'], old['base_sha'])
            with patch.object(c, 'bridge', side_effect=lambda args, body=None: catalog() if args[0] == 'catalog' else {}):
                self.assertNotIn('dashboard_tracking_error', again.init(config))

    def fixture(self, tmp):
        co = c.Coordinator(Path(tmp) / 'state.json')
        context_file = Path(tmp) / 'child.context.json'; context_file.write_text('{}')
        spec = Path(tmp) / 'spec.md'; spec.write_text('R1')
        log = Path(tmp) / 'log'; log.write_text('passed')
        bot = catalog()['bots'][1]
        candidate = {'repository': '/repo', 'worktree': '/repo/tree', 'branch': 'feature', 'base_sha': 'a'*40, 'head_sha': 'b'*40, 'dirty': False}
        artifact = lambda path: {'name': path.name, 'path': str(path), 'sha256': c.digest(path.read_bytes())}
        ctx = {'stage': 'verify_completion', 'executor': bot, 'candidate': candidate, 'scope_key': 'batch:final:combined', 'review_round': 1,
               'context_sha256': c.digest(context_file.read_bytes()), 'requirements': ['notes:R1'], 'specs': [{'id': 'notes', 'file': str(spec), 'sha256': c.digest(spec.read_bytes())}]}
        receipt = {'id': 'receipt', 'session_id': 'source', 'bot_id': bot['id'], 'provider': bot['provider'], 'model': None,
                   'report': {'stage': ctx['stage'], 'candidate': candidate.copy(), 'scope_key': ctx['scope_key'], 'review_round': 1, 'verdict': 'passed',
                              'specs': [{'id': 'notes', 'file': str(spec)}], 'checks': [{'status': 'passed', 'evidence': [str(log)]}],
                              'coverage': [{'spec_id': 'notes', 'requirement_id': 'R1', 'status': 'passed', 'evidence': [str(log)]}]},
                   'artifacts': [{'reference': str(path), 'attachment': artifact(path)} for path in [spec, log]]}
        child = {'spec': {'key': 'final'}, 'state': 'awaiting_review', 'session_id': 'source', 'inputs': [artifact(context_file), artifact(spec)], 'receipts': [receipt]}
        graph = {'tasks': [child], 'executions': [], 'revision': 5}
        co.state = {'contexts': {'final': ctx}}
        return co, candidate, graph, receipt, log

    def test_candidate_evidence_coverage_and_origin_are_verified(self):
        for mutation in ['none', 'worktree', 'hash', 'coverage', 'scope', 'origin', 'spec', 'config']:
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as tmp:
                co, candidate, graph, receipt, log = self.fixture(tmp)
                cat = catalog()
                if mutation == 'worktree': receipt['report']['candidate']['worktree'] = '/wrong'
                if mutation == 'hash': log.write_text('replaced')
                if mutation == 'coverage': receipt['report']['coverage'][0]['status'] = 'skipped'
                if mutation == 'scope': receipt['report']['review_round'] = 2
                if mutation == 'origin': receipt['session_id'] = 'prerequisite'
                if mutation == 'spec': receipt['report']['specs'] = []
                if mutation == 'config': cat['bots'][1]['config_version'] = 2
                with patch.object(co, 'graph', return_value=graph), patch.object(co, 'identity', return_value=candidate), patch.object(c, 'bridge', return_value=cat):
                    if mutation == 'none': self.assertEqual(co.verify('final')['receipt']['id'], 'receipt')
                    else:
                        with self.assertRaises(c.Blocked): co.verify('final')

    def test_acceptance_transition_is_applied_only_after_engine_success(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'head_sha': 'old', 'orchestration_id': 'run', 'contexts': {'child': {}}}
            co.graph = lambda: {'tasks': [{'spec': {'key': 'child'}, 'state': 'awaiting_review'}]}
            co.verify = lambda _: {'candidate': {'head_sha': 'new'}, 'receipt': {'id': 'r', 'report': {'verdict': 'passed'}}, 'revision': 4}
            with patch.object(c, 'bridge', side_effect=[c.Blocked('lost response'), {'engine_instance':'one'}]):
                with self.assertRaises(c.Blocked): co.accept('child', 'Checked evidence')
            persisted = c.read(co.path)
            self.assertEqual(persisted['head_sha'], 'old')
            self.assertNotIn('accepted_verdict', persisted['contexts']['child'])
            self.assertEqual(persisted['pending']['on_success']['head_sha'], 'new')
            resumed = c.Coordinator(co.path)
            with patch.object(c, 'bridge', return_value={'id': 'run'}): resumed.recover()
            self.assertEqual(resumed.state['head_sha'], 'new')
            self.assertEqual(resumed.state['contexts']['child']['accepted_receipt'], 'r')

    def test_abandon_requires_engine_proof_of_absence_and_records_decision(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'pending': {'args': ['update', 'run', '--revision', '3', '--key', 'accept-task'], 'body': {}, 'last_error': {'kind':'refusal'}, 'engine_instance':'one'}, 'head_sha': 'old', 'contexts': {}}
            with patch.object(c, 'bridge', return_value={'applied': True}):
                with self.assertRaises(c.Blocked): co.recover(True, 'Cancelled by user')
            self.assertIn('pending', co.state)
            with patch.object(c, 'bridge', return_value={'applied': False}) as bridge:
                co.recover(True, 'Confirmed cancelled; no acceptance applied')
                bridge.assert_called_once_with(['lookup', '--key', 'update:run:accept-task'])
            self.assertNotIn('pending', co.state)
            self.assertEqual(co.state['head_sha'], 'old')
            self.assertEqual(co.state['recovery_decisions'][0]['action'], 'abandon')

    def test_explicit_adoption_preserves_rejection_and_never_resets_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'head_sha': 'old', 'contexts': {'child': {'stage':'implement_change'}}}
            co.graph = lambda: {'tasks': [{'spec': {'key': 'child'}, 'state': 'failed'}]}
            co.identity = lambda **_: {'head_sha': 'retained'}
            co.adopt_head('child', 'User chose to retain the committed partial implementation')
            self.assertEqual(co.state['head_sha'], 'retained')
            self.assertNotIn('accepted_verdict', co.state['contexts']['child'])
            self.assertEqual(co.state['recovery_decisions'][0]['previous_head'], 'old')

    def test_aliases_use_single_family_provider_and_multifamily_requires_vendor(self):
        for alias in ['sonnet', 'opus', 'haiku', None]:
            self.assertEqual(c.family({'provider': 'claude', 'model': alias}), 'anthropic')
        self.assertEqual(c.family({'provider': 'opencode', 'model': 'anthropic/claude-sonnet-4'}), 'anthropic')
        self.assertIsNone(c.family({'provider': 'opencode', 'model': 'random-o1-alias'}))

    def test_passing_probe_needs_an_attached_observed_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, candidate, graph, receipt, log = self.fixture(tmp)
            context = co.state['contexts']['final']; context.update(stage='qa_probe', scope_key=None, review_round=None)
            receipt['report'].update(stage='qa_probe', scope_key=None, review_round=None, checks=[])
            with patch.object(co, 'graph', return_value=graph), patch.object(co, 'identity', return_value=candidate), patch.object(c, 'bridge', return_value=catalog()):
                with self.assertRaisesRegex(c.Blocked, 'observed checks'): co.verify('final')

    def test_dispatch_cannot_overlap_or_reset_correction_scope_or_ignore_dependencies(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'config': {'batch_id': 'batch'}, 'contexts': {'root': {'stage':'implement_change','root_key':'root'}, 'fix': {'stage':'implement_change','root_key':'root'}}}
            request={'stage':'review_change','scope_id':'fix','title':'Review','instructions':'Check','acceptance_criteria':['R1']}
            graph={'tasks':[{'spec':{'key':'root'},'state':'succeeded'}]}
            with patch.object(co,'graph',return_value=graph),patch.object(c,'bridge',return_value=catalog()):
                with self.assertRaisesRegex(c.Blocked,'original implementation root'): co.dispatch(request)
                request.update(stage='implement_change',key='new',depends_on=['missing'])
                with self.assertRaisesRegex(c.Blocked,'dependency'): co.dispatch(request)
                request['depends_on']=[]
                with self.assertRaisesRegex(c.Blocked,'correction_of'): co.dispatch(request)
                graph['tasks'][0]['state']='awaiting_review'
                with self.assertRaisesRegex(c.Blocked,'reserved'): co.dispatch(request)

    def test_ready_requires_accepted_review_and_latest_final(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'base_sha':'base','config':{'batch_id':'batch'},'contexts':{'root':{'root_key':'root','stage':'implement_change'}}}
            co.graph=lambda:{'tasks':[{'spec':{'key':'root'},'state':'succeeded'}]}
            co.identity=lambda:{'head_sha':'head'}
            with self.assertRaisesRegex(c.Blocked,'No accepted review'): co.ready()

    def test_abandoned_dispatch_archives_context_and_does_not_reserve_root(self):
        with tempfile.TemporaryDirectory() as tmp:
            co=c.Coordinator(Path(tmp)/'state.json')
            co.state={'contexts':{'root':{'stage':'implement_change','root_key':'root'}}, 'pending':{'args':['update','run','--revision','2','--key','dispatch-root'],'body':{},'last_error':{'kind':'refusal'},'engine_instance':'one'}}
            with patch.object(c,'bridge',return_value={'applied':False,'engine_instance':'one'}): co.recover(True,'Workflow removed before dispatch; retry after restoring it')
            self.assertNotIn('root',co.state['contexts'])
            self.assertEqual(co.state['abandoned_contexts'][0]['key'],'root')
            self.assertNotIn('pending',co.state)

    def test_mutation_is_recorded_then_sent_without_a_presend_lookup(self):
        with tempfile.TemporaryDirectory() as tmp:
            co = c.Coordinator(Path(tmp) / 'state.json')
            co.state = {'orchestration_id': 'run'}
            args = ['update', 'run', '--revision', '3', '--key', 'stable']
            recorded = lambda *_: self.assertEqual(c.read(co.path)['pending']['args'], args) or {'id': 'run'}
            with patch.object(c, 'bridge', side_effect=recorded) as bridge:
                co.mutate(args, {'add': []})
                bridge.assert_called_once_with(args, {'add': []})

    def test_failed_dispatch_send_leaves_no_orphan_context_and_recovers_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, request = dispatcher(tmp)
            engine = Engine(fail=lambda args: 'dispatch-impl' in ' '.join(args) and c.Blocked('connection lost'))
            with patch.object(c, 'bridge', side_effect=engine):
                with self.assertRaises(c.Blocked): co.dispatch(request)
            persisted = c.read(co.path)
            self.assertNotIn('impl', persisted['contexts'])
            self.assertEqual(persisted['pending']['on_success']['context']['request'], request)
            engine.fail = None
            again = resumed(co)
            with patch.object(c, 'bridge', side_effect=engine):
                with self.assertRaisesRegex(c.Blocked, 'recover'): again.dispatch(request)
                again.recover()
                self.assertTrue(again.state['contexts']['impl']['context_path'].endswith('impl.v1.context.json'))
                self.assertEqual(again.dispatch(request)['resume']['spec']['key'], 'impl')
            self.assertEqual([t['spec']['manual_start'] for t in engine.tasks], [False])

    def test_dispatch_interrupted_before_recording_its_operation_replays_identically(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, request = dispatcher(tmp)
            real = c.atomic
            def dies_recording_dispatch(path, value):
                if Path(path) == co.path and 'dispatch-impl' in json.dumps(value.get('pending')): raise Crash()
                real(path, value)
            engine = Engine()
            with patch.object(c, 'bridge', side_effect=engine), patch.object(c, 'atomic', side_effect=dies_recording_dispatch):
                with self.assertRaises(Crash): co.dispatch(request)
            persisted = c.read(co.path)
            self.assertNotIn('impl', persisted['contexts'])
            self.assertNotIn('pending', persisted)
            with patch.object(c, 'bridge', side_effect=engine):
                graph = resumed(co).dispatch(request)
            self.assertEqual([t['spec']['manual_start'] for t in graph['tasks']], [False])
            self.assertIn('impl', c.read(co.path)['contexts'])

    def test_refused_dispatch_abandon_archives_the_pending_context_and_retries_with_a_new_version(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, request = dispatcher(tmp)
            engine = Engine(fail=lambda args: args[0] == 'update' and c.AppRefusal('Workflow missing'))
            with patch.object(c, 'bridge', side_effect=engine):
                with self.assertRaises(c.AppRefusal): co.dispatch(request)
                persisted = c.read(co.path)
                self.assertNotIn('impl', persisted['contexts'])
                sent = persisted['pending']['on_success']['context']
                reference = 'User restored the workflow; retry the same key'
                co.recover(True, reference)
            self.assertNotIn('impl', co.state['contexts'])
            self.assertEqual(co.state['abandoned_contexts'], [{'key': 'impl', 'reference': reference, 'context': sent}])
            first = Path(sent['context_path']).read_bytes()
            engine.fail = None
            with patch.object(c, 'bridge', side_effect=engine):
                resumed(co).dispatch(request)
            retried = c.read(co.path)['contexts']['impl']
            self.assertTrue(retried['context_path'].endswith('impl.v2.context.json'))
            self.assertEqual(Path(sent['context_path']).read_bytes(), first)

    def test_unsent_legacy_context_does_not_block_its_own_identical_dispatch(self):
        for placeholder in [False, True]:
            with self.subTest(placeholder=placeholder), tempfile.TemporaryDirectory() as tmp:
                co, request = dispatcher(tmp)
                engine = Engine()
                with patch.object(c, 'bridge', side_effect=engine):
                    if placeholder: co.mutate(['start', '--key', 'dev-batch'], {'tasks': [{'key': 'impl', 'files': [], 'manual_start': True}]})
                    else: co.state['orchestration_id'] = 'run'
                    # Written by an older helper before a send that never happened.
                    co.state['contexts']['impl'] = {'stage': 'implement_change', 'root_key': 'impl', 'request': request}
                    co.save()
                    graph = resumed(co).dispatch(request)
                self.assertEqual([t['spec']['manual_start'] for t in graph['tasks']], [False])

    def test_transport_uncertainty_blocks_abandonment_until_engine_restart(self):
        with tempfile.TemporaryDirectory() as tmp:
            co=c.Coordinator(Path(tmp)/'state.json')
            co.state={'contexts':{},'pending':{'args':['update','run','--revision','2','--key','accept-root'],'body':{},'last_error':{'kind':'refusal'},'engine_instance':'one','transport_uncertain':True,'uncertain_observed_instance':'one'}}
            with patch.object(c,'bridge',return_value={'applied':False,'engine_instance':'one'}):
                with self.assertRaisesRegex(c.Blocked,'still be processing'): co.recover(True,'Inspect refusal')
            with patch.object(c,'bridge',return_value={'applied':False,'engine_instance':'two'}): co.recover(True,'User restarted app and refusal confirms no acceptance')
            self.assertNotIn('pending',co.state)

    def test_uncertain_send_without_observation_cannot_use_presend_instance(self):
        with tempfile.TemporaryDirectory() as tmp:
            co=c.Coordinator(Path(tmp)/'state.json')
            co.state={'contexts':{},'pending':{'args':['update','run','--revision','2','--key','accept-root'],'body':{},'last_error':{'kind':'refusal'},'engine_instance':'old-before-send','transport_uncertain':True}}
            with patch.object(c,'bridge',return_value={'applied':False,'engine_instance':'new-after-send'}):
                with self.assertRaisesRegex(c.Blocked,'still be processing'): co.recover(True,'App restarted before the request arrived')
            self.assertEqual(co.state['pending']['uncertain_observed_instance'],'new-after-send')

    def test_ready_success_and_unreviewed_code_after_review(self):
        with tempfile.TemporaryDirectory() as tmp:
            co,candidate,graph,receipt,log=self.fixture(tmp)
            co.state.update(base_sha='a'*40,config={'batch_id':'batch'},worktree='/candidate',approvals={'notes':{'sha256':co.state['contexts']['final']['specs'][0]['sha256']}})
            graph['tasks'][0]['state']='succeeded'
            graph['tasks'][0]['spec']['key']='final'
            co.state['contexts'].update(root={'stage':'implement_change','root_key':'root','accepted_head':'b'*40}, review={'stage':'review_change','scope_key':'batch:task:root','accepted_verdict':'passed','accepted_head':'b'*40})
            graph['tasks']=[{'spec':{'key':'root'},'state':'succeeded'},{'spec':{'key':'review'},'state':'succeeded'}]+graph['tasks']
            with patch.object(co,'graph',return_value=graph),patch.object(co,'identity',return_value=candidate),patch.object(c,'bridge',return_value=catalog()),patch.object(c,'ancestor',return_value=True),patch.object(c,'git',return_value=b'') as git:
                self.assertTrue(co.ready()['ready'])
                self.assertIn('--no-renames', git.call_args.args)
                with patch.object(c,'git',return_value=b'src/unreviewed.rs\0'):
                    with self.assertRaisesRegex(c.Blocked,'Code changed'): co.ready()

    def test_existing_parent_acceptance_is_observed_without_duplicate_review(self):
        with tempfile.TemporaryDirectory() as tmp:
            co=c.Coordinator(Path(tmp)/'state.json')
            co.state={'head_sha':'old','orchestration_id':'run','contexts':{'task':{}}}
            co.graph=lambda:{'tasks':[{'spec':{'key':'task'},'state':'succeeded','review':'Accepted in parent UI'}]}
            co.verify=lambda _: {'candidate':{'head_sha':'new'},'receipt':{'id':'r','report':{'verdict':'passed'}}}
            with patch.object(c,'bridge',return_value={'applied':False}) as bridge:
                co.accept('task','Inspect existing decision')
                self.assertEqual(bridge.call_count,1)
                self.assertEqual(bridge.call_args.args[0][0],'lookup')
            self.assertEqual(co.state['head_sha'],'new')
            self.assertEqual(co.state['recovery_decisions'][0]['action'],'observed_acceptance')


class Publication(unittest.TestCase):
    def fixture(self, tmp, forge):
        co = c.Coordinator(Path(tmp) / 'state.json')
        candidate = {'head_sha': 'b'*40}
        auth = {'authorized': True, 'approval_reference': 'User approval #1', 'forge': forge, 'branch': 'feature', 'base': 'main',
                'remote': 'origin', 'remote_url': f'git@{forge}.com:owner/repo.git', 'repository': f'{forge}.com/owner/repo'}
        co.state = {'config': {'publication': auth, 'branch': 'feature'}, 'worktree': '/candidate', 'contexts': {'final': {'stage': 'verify_completion'}}}
        body = Path(tmp) / 'body.md'; body.write_text('Exact body\nwith `literal` text\n')
        co.identity = lambda: candidate
        co.ready = lambda: {'candidate': candidate}
        co.graph = lambda: {'tasks': [{'state': 'succeeded', 'spec': {'key': 'final'}}]}
        co.verify = lambda _: {'receipt': {'report': {'verdict': 'passed'}}, 'candidate': candidate}
        def git(_, *args):
            if args[:2] == ('remote', 'get-url'): return (auth['remote_url']+'\n').encode()
            if args[0] == 'ls-remote': return (candidate['head_sha']+'\trefs/heads/feature\n').encode()
            return b''
        return co, body, git

    def test_both_forges_create_once_and_reconcile_uncertain_response(self):
        for forge in ['github', 'gitlab']:
            with self.subTest(forge=forge), tempfile.TemporaryDirectory() as tmp:
                co, body, git = self.fixture(tmp, forge)
                with patch.object(p, 'git', side_effect=git), patch.object(p, 'find_existing', side_effect=[[], [{'url': 'https://forge/1', 'open': True}]]), patch.object(p, 'command'):
                    calls = []
                    result = p.publish(co, 'Title', body, lambda args, **kw: calls.append(args) or b'url')
                self.assertTrue(result['candidate_published']); self.assertEqual(len(calls), 1)
                self.assertNotIn('--auto-merge', calls[0])
                self.assertIn('--body-file' if forge == 'github' else '--description-file', calls[0])
                # A lost response, including after successful remote creation, must
                # query the exact branch pair and never repeat create blindly.
                co.state['publication_state']['phase'] = 'creating'
                with patch.object(p, 'git', side_effect=git), patch.object(p, 'find_existing', return_value=[]):
                    with self.assertRaisesRegex(c.Blocked, 'uncertain'): p.publish(co, 'Title', body, lambda *_: self.fail('duplicate create'))
                with patch.object(p, 'git', side_effect=git), patch.object(p, 'find_existing', return_value=[{'url': 'https://forge/1', 'open': True}]):
                    self.assertTrue(p.publish(co, 'Title', body, lambda *_: self.fail('duplicate create'))['existing'])

    def test_local_only_never_calls_forge_or_git(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, body, _ = self.fixture(tmp, 'github'); co.state['config']['publication'] = None
            with patch.object(p, 'git') as git:
                with self.assertRaisesRegex(c.Blocked, 'Local-only'): p.publish(co, 'Title', body)
                git.assert_not_called()

    def test_remote_change_and_closed_request_do_not_publish(self):
        with tempfile.TemporaryDirectory() as tmp:
            co, body, git = self.fixture(tmp, 'gitlab')
            with patch.object(p, 'git', return_value=b'git@gitlab.com:wrong/repo.git\n'):
                with self.assertRaisesRegex(c.Blocked, 'remote changed'): p.publish(co, 'Title', body)
            with patch.object(p, 'git', side_effect=git), patch.object(p, 'find_existing', return_value=[{'url': 'url', 'open': False}]):
                with self.assertRaisesRegex(c.Blocked, 'closed'): p.publish(co, 'Title', body)

    def test_parses_forge_responses_and_uses_explicit_gitlab_host(self):
        gh=[{'url':'https://github.com/a/b/pull/1','state':'OPEN','headRefName':'feature','baseRefName':'main','isCrossRepository':False},
            {'url':'fork','state':'OPEN','headRefName':'feature','baseRefName':'main','isCrossRepository':True}]
        gl=[{'web_url':'https://gitlab.com/a/b/-/merge_requests/1','state':'opened','source_branch':'feature','target_branch':'main','source_project_id':12,'target_project_id':12}]
        self.assertEqual(p.find_existing('github','github.com/a/b','feature','main',lambda *_:json.dumps(gh).encode()),[{'url':gh[0]['url'],'open':True}])
        calls=[]
        result=p.find_existing('gitlab','gitlab.com/a/b','feature','main',lambda args: calls.append(args) or json.dumps(gl).encode())
        self.assertEqual(result,[{'url':gl[0]['web_url'],'open':True}])
        self.assertIn('https://gitlab.com/a/b',calls[0])
        for url in ['https://github.com/a/b.git','git@github.com:a/b.git','ssh://' + 'git@github.com' + '/a/b.git']:
            self.assertEqual(p.remote_identity(url),('github.com','a/b'))

    def test_explicit_absence_reconciliation_allows_one_new_attempt(self):
        with tempfile.TemporaryDirectory() as tmp:
            co,body,git=self.fixture(tmp,'github')
            with patch.object(p,'git',side_effect=git),patch.object(p,'find_existing',return_value=[]):
                with self.assertRaises(c.Blocked): p.publish(co,'Title',body,lambda *a,**k: (_ for _ in ()).throw(c.Blocked('lost')))
            self.assertEqual(co.state['publication_state']['phase'],'creating')
            with patch.object(p,'git',side_effect=git),patch.object(p,'find_existing',side_effect=[[],[{'url':'https://forge/1','open':True}]]):
                result=p.publish(co,'Title',body,lambda *a,**k:b'created',reconciled_absent='User verified no request was created after the rejected call')
            self.assertTrue(result['candidate_published'])
            self.assertEqual(len(co.state['publication_reconciliations']),1)


if __name__ == '__main__': unittest.main()
