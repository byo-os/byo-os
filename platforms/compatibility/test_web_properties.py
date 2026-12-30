import json
import unittest

import web_properties as audit


class PropertyAuditTests(unittest.TestCase):
    def test_inventory_includes_each_registered_kind_and_browser_page(self):
        observed, _ = audit.traces()
        kinds = {row[0] for row in audit.property_rows(observed)}
        self.assertFalse(audit.providers().keys() - kinds)
        pages = set(json.loads(audit.SNAPSHOT.read_text()))
        self.assertEqual(pages | {'screenshot'},
                         {p.parent.name for p in audit.ROOT.glob('apps/*/Cargo.toml')})

    def test_public_compositor_fields(self):
        fields = audit.compositor()
        self.assertIn(('view', 'clip-corners'), fields)
        self.assertNotIn(('view', 'tw-border-sides'), fields)
        self.assertEqual(fields['view', 'background-color'], fields['layer', 'background-color'])

    def test_tables_respect_kind(self):
        fields = audit.manuals()
        self.assertIn(('source-item', 'badge'), fields)
        self.assertIn(('font-well', 'label'), fields)
        self.assertNotIn(('font-dialog', 'label'), fields)
        self.assertIn(('toolbar-item', 'priority'), fields)
        self.assertIn(('button', 'priority'), fields)

    def test_reads_do_not_imply_support(self):
        observed = {('button', 'new-key'): {'sample': 'read'},
                    ('tab-view', 'variant'): {'sample': 'read'}}
        rows = {r[:2]:r[2] for r in audit.property_rows(observed)}
        self.assertEqual(rows['button', 'new-key'], 'Review')
        self.assertEqual(rows['tab-view', 'variant'], 'Gap')
        self.assertEqual(rows['app-window', 'min-width'], 'Gap')
        self.assertEqual(rows['text-field', 'rich'], 'Partial')
        self.assertEqual(rows['setting', 'key'], 'Service')

    def test_literal_arrays_stop_at_their_own_closing_bracket(self):
        text = '''p.put("text", id, &[val("content", "]"), val("class", styles[i])]);
                  p.patch("view", "v", &[flag("hidden")]); val("event", 0);'''
        self.assertEqual([pair for pair, _ in audit.inline_pairs(text)],
                         [('text','content'), ('text','class'), ('view','hidden')])

    def test_tokens_need_a_specific_match(self):
        tokens = ['bg-raised', 'shadow-lg', 'gap-buttons', 'px-[11px]', 'phone:px-[11px]']
        rows = {r[0]:r[1] for r in audit.class_rows({},dict.fromkeys(tokens,{'sample'}))}
        for token in tokens[:-1]:
            self.assertTrue(rows[token], token)
        self.assertFalse(rows[tokens[-1]])
        self.assertIn('skin-button',rows)
