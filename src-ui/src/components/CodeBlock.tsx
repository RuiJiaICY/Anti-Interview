import React, { useState, useEffect, useRef, useCallback } from 'react';
import { PrismLight as SyntaxHighlighter } from 'react-syntax-highlighter';
import { oneDark, oneLight } from 'react-syntax-highlighter/dist/esm/styles/prism';
import python from 'react-syntax-highlighter/dist/esm/languages/prism/python';
import javascript from 'react-syntax-highlighter/dist/esm/languages/prism/javascript';
import typescript from 'react-syntax-highlighter/dist/esm/languages/prism/typescript';
import java from 'react-syntax-highlighter/dist/esm/languages/prism/java';
import cpp from 'react-syntax-highlighter/dist/esm/languages/prism/cpp';
import c from 'react-syntax-highlighter/dist/esm/languages/prism/c';
import go from 'react-syntax-highlighter/dist/esm/languages/prism/go';
import sql from 'react-syntax-highlighter/dist/esm/languages/prism/sql';
import bash from 'react-syntax-highlighter/dist/esm/languages/prism/bash';
import json from 'react-syntax-highlighter/dist/esm/languages/prism/json';
import css from 'react-syntax-highlighter/dist/esm/languages/prism/css';
import markdown from 'react-syntax-highlighter/dist/esm/languages/prism/markdown';

SyntaxHighlighter.registerLanguage('python', python);
SyntaxHighlighter.registerLanguage('javascript', javascript);
SyntaxHighlighter.registerLanguage('typescript', typescript);
SyntaxHighlighter.registerLanguage('java', java);
SyntaxHighlighter.registerLanguage('cpp', cpp);
SyntaxHighlighter.registerLanguage('c', c);
SyntaxHighlighter.registerLanguage('go', go);
SyntaxHighlighter.registerLanguage('sql', sql);
SyntaxHighlighter.registerLanguage('bash', bash);
SyntaxHighlighter.registerLanguage('json', json);
SyntaxHighlighter.registerLanguage('css', css);
SyntaxHighlighter.registerLanguage('markdown', markdown);
import '../styles/codeblock.css';

interface CodeBlockProps {
  code: string;
  language: string;
}

function CodeBlockInner({ code, language }: CodeBlockProps) {
  const [copied, setCopied] = useState(false);
  const [isLight, setIsLight] = useState(false);
  const copiedTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const clipboardTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Watch for theme changes on <html> class
  useEffect(() => {
    const check = () => setIsLight(document.documentElement.classList.contains('light'));
    check();
    const observer = new MutationObserver(check);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['class'] });
    return () => observer.disconnect();
  }, []);

  // Clean up timers on unmount to prevent memory leaks
  useEffect(() => {
    return () => {
      if (copiedTimerRef.current) clearTimeout(copiedTimerRef.current);
      if (clipboardTimerRef.current) clearTimeout(clipboardTimerRef.current);
    };
  }, []);

  const handleCopy = useCallback(async () => {
    await navigator.clipboard.writeText(code);
    setCopied(true);

    // Clear previous timers if copy is clicked again before they fire
    if (copiedTimerRef.current) clearTimeout(copiedTimerRef.current);
    if (clipboardTimerRef.current) clearTimeout(clipboardTimerRef.current);

    copiedTimerRef.current = setTimeout(() => setCopied(false), 2000);
    // auto_clear_clipboard: clear clipboard after 5s to prevent monitoring tools from reading it
    clipboardTimerRef.current = setTimeout(() => {
      navigator.clipboard.writeText('').catch(() => {});
    }, 5000);
  }, [code]);

  return (
    <div className="code-block-wrapper">
      <div className="code-block-header">
        <span className="code-lang-badge">{language}</span>
        <button
          className={`copy-btn ${copied ? 'copied' : ''}`}
          onClick={handleCopy}
        >
          {copied ? '已复制!' : '复制'}
        </button>
      </div>
      <SyntaxHighlighter
        language={language}
        style={isLight ? oneLight : oneDark}
        customStyle={{
          background: isLight ? 'rgba(248, 248, 252, 0.98)' : 'rgba(28, 28, 34, 0.95)',
          padding: '14px',
          fontSize: '13px',
          lineHeight: '1.5',
          fontFamily: "Consolas, 'Fira Code', monospace",
        }}
        showLineNumbers
        lineNumberStyle={{
          color: isLight ? '#bbb' : '#444',
          fontSize: '11px',
          minWidth: '2.5em',
        }}
      >
        {code}
      </SyntaxHighlighter>
    </div>
  );
}

export const CodeBlock = React.memo(CodeBlockInner);
