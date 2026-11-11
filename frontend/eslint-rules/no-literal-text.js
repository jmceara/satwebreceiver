// SPDX-License-Identifier: GPL-3.0-or-later

// Local ESLint rule: components contain no literal interface text. Text comes from the translation
// catalog (docs/frontend/i18n.md). Checked: rendered text and the attributes people read
// (aria-label, title, alt, placeholder). Strings without letters (for example "*") and the product
// name are allowed.

const HUMAN_ATTRIBUTES = new Set(['aria-label', 'title', 'alt', 'placeholder']);
const ALLOWED_TEXT = new Set(['SatWebReceiver']);

/** @param {unknown} value */
function isLiteralText(value) {
  return typeof value === 'string' && /\p{L}/u.test(value) && !ALLOWED_TEXT.has(value.trim());
}

/** @type {import('eslint').Rule.RuleModule} */
const rule = {
  meta: {
    type: 'problem',
    docs: { description: 'Disallow literal interface text in components; use the translation catalog.' },
    schema: [],
    messages: {
      literal: 'Literal text "{{text}}" in a component. Use the translation catalog (docs/frontend/i18n.md).',
    },
  },
  create(context) {
    /** @param {import('estree').Node} node @param {string} text */
    function report(node, text) {
      context.report({ node, messageId: 'literal', data: { text: text.trim() } });
    }

    /** @param {any} node */
    function humanAttributeName(node) {
      return node.type === 'JSXAttribute' && node.name.type === 'JSXIdentifier' && HUMAN_ATTRIBUTES.has(node.name.name);
    }

    return {
      JSXText(node) {
        if (isLiteralText(node.value)) report(node, node.value);
      },
      JSXAttribute(node) {
        if (humanAttributeName(node) && node.value?.type === 'Literal' && isLiteralText(node.value.value)) {
          report(node, String(node.value.value));
        }
      },
      JSXExpressionContainer(node) {
        const parent = node.parent;
        // An expression in an attribute counts only for the attributes people read.
        if (parent.type === 'JSXAttribute' && !humanAttributeName(parent)) return;
        const expression = node.expression;
        if (expression.type === 'Literal' && isLiteralText(expression.value)) {
          report(node, String(expression.value));
        } else if (
          expression.type === 'TemplateLiteral' &&
          expression.expressions.length === 0 &&
          isLiteralText(expression.quasis[0]?.value.cooked)
        ) {
          report(node, String(expression.quasis[0]?.value.cooked));
        }
      },
    };
  },
};

export default rule;
