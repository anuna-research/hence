/**
 * spl.js — Spindle Lisp (SPL) + Bash syntax highlighting for hence docs
 *
 * Usage:
 *   <code class="language-spl">...</code>   → SPL highlighting
 *   <code class="language-bash">...</code>  → Bash highlighting
 *
 * Reads textContent (strips any existing manual spans), then sets innerHTML
 * to the highlighted version.  No external dependencies.
 */
(function () {
  'use strict';

  // ── SPL keyword sets ─────────────────────────────────────────

  var SPL_KEYWORDS = new Set([
    // Top-level forms
    'given', 'always', 'normally', 'except', 'prefer', 'meta',
    'claims', 'trusts', 'decays', 'threshold', 'during',
    // Connectives
    'not', 'and',
    // Modal operators
    'must', 'may', 'forbidden',
    // Temporal
    'moment', 'inf',
    // Trust decay models
    'exponential', 'linear', 'step',
  ]);

  // ── Helpers ──────────────────────────────────────────────────

  function esc(s) {
    return s.replace(/&/g, '&amp;')
            .replace(/</g, '&lt;')
            .replace(/>/g, '&gt;');
  }

  function span(cls, text) {
    return '<span class="' + cls + '">' + esc(text) + '</span>';
  }

  // ── SPL tokenizer ────────────────────────────────────────────

  function tokenizeSPL(src) {
    var out = '';
    var i = 0;
    var n = src.length;

    while (i < n) {
      var ch = src[i];

      // ── Comment: ; to end of line
      if (ch === ';') {
        var j = i;
        while (j < n && src[j] !== '\n') j++;
        out += span('cmt', src.slice(i, j));
        i = j;
        continue;
      }

      // ── String: "..."
      if (ch === '"') {
        var j = i + 1;
        while (j < n && src[j] !== '"') {
          if (src[j] === '\\') j++;
          j++;
        }
        j++;
        out += span('str', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Variable: ?identifier
      if (ch === '?' && i + 1 < n && /[a-zA-Z_]/.test(src[i + 1])) {
        var j = i + 1;
        while (j < n && /[a-zA-Z0-9_\-]/.test(src[j])) j++;
        out += span('sym', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Claims meta keys: :at :sig :id :note
      if (ch === ':' && i + 1 < n && /[a-zA-Z]/.test(src[i + 1])) {
        var j = i + 1;
        while (j < n && /[a-zA-Z0-9\-_]/.test(src[j])) j++;
        out += span('op', src.slice(i, j));
        i = j;
        continue;
      }

      // ── ~negation prefix (bare tilde, e.g. ~flies)
      if (ch === '~') {
        var j = i + 1;
        while (j < n && /[a-zA-Z0-9_\-]/.test(src[j])) j++;
        if (j > i + 1) {
          out += span('kw', '~') + span('id', src.slice(i + 1, j));
        } else {
          out += esc(ch);
          j = i + 1;
        }
        i = j;
        continue;
      }

      // ── Number: starts with digit, or -/+ followed by digit or inf
      if (/[0-9]/.test(ch) ||
          ((ch === '-' || ch === '+') && i + 1 < n && /[0-9i]/.test(src[i + 1]))) {
        var j = i;
        if (ch === '-' || ch === '+') j++;
        // check for -inf / +inf
        if (j < n && src[j] === 'i' && src.slice(j, j + 3) === 'inf') {
          j += 3;
          out += span('op', src.slice(i, j));
        } else {
          while (j < n && /[0-9\.]/.test(src[j])) j++;
          out += span('num', src.slice(i, j));
        }
        i = j;
        continue;
      }

      // ── Identifier / keyword / bare inf
      if (/[a-zA-Z_]/.test(ch)) {
        var j = i;
        while (j < n && /[a-zA-Z0-9_\-\.]/.test(src[j])) j++;
        var word = src.slice(i, j);
        if (SPL_KEYWORDS.has(word)) {
          out += span('kw', word);
        } else if (word === 'true' || word === 'false') {
          out += span('op', word);
        } else {
          out += span('id', word);
        }
        i = j;
        continue;
      }

      // ── Agent/role prefixes like agent: supervisor: evaluator:
      // (these are caught as identifiers above, with the colon as punctuation)

      // ── Everything else (parens, spaces, newlines, punctuation)
      out += esc(ch);
      i++;
    }

    return out;
  }

  // ── Bash tokenizer ───────────────────────────────────────────

  var BASH_KEYWORDS = new Set([
    'export', 'if', 'then', 'else', 'elif', 'fi', 'for', 'while',
    'do', 'done', 'case', 'esac', 'in', 'function', 'return',
    'source', 'echo', 'read', 'exit', 'set', 'unset', 'local',
  ]);

  function tokenizeBash(src) {
    var out = '';
    var i = 0;
    var n = src.length;

    while (i < n) {
      var ch = src[i];

      // ── Comment: # to end of line (but not inside strings)
      if (ch === '#') {
        var j = i;
        while (j < n && src[j] !== '\n') j++;
        out += span('cmt', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Double-quoted string
      if (ch === '"') {
        var j = i + 1;
        while (j < n && src[j] !== '"') {
          if (src[j] === '\\') j++;
          j++;
        }
        j++;
        out += span('str', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Single-quoted string
      if (ch === "'") {
        var j = i + 1;
        while (j < n && src[j] !== "'") j++;
        j++;
        out += span('str', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Variable: $VAR or ${VAR}
      if (ch === '$') {
        var j = i + 1;
        if (j < n && src[j] === '{') {
          j++;
          while (j < n && src[j] !== '}') j++;
          j++;
        } else {
          while (j < n && /[a-zA-Z0-9_]/.test(src[j])) j++;
        }
        out += span('sym', src.slice(i, j));
        i = j;
        continue;
      }

      // ── Identifier / keyword
      if (/[a-zA-Z_]/.test(ch)) {
        var j = i;
        while (j < n && /[a-zA-Z0-9_\-\/\.]/.test(src[j])) j++;
        var word = src.slice(i, j);
        if (BASH_KEYWORDS.has(word)) {
          out += span('kw', word);
        } else if (word === 'hence') {
          out += span('kw', word);
        } else {
          out += span('id', word);
        }
        i = j;
        continue;
      }

      out += esc(ch);
      i++;
    }

    return out;
  }

  // ── Apply on DOMContentLoaded ────────────────────────────────

  document.addEventListener('DOMContentLoaded', function () {
    document.querySelectorAll('pre > code.language-spl').forEach(function (el) {
      el.innerHTML = tokenizeSPL(el.textContent);
    });
    document.querySelectorAll('pre > code.language-bash').forEach(function (el) {
      el.innerHTML = tokenizeBash(el.textContent);
    });
  });

})();
