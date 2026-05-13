/**
 * Shared UI components and utilities used by both ResultPanel and AudioPanel.
 */

// Platform-aware shortcut labels: ⌥ (Option) on macOS, Ctrl on Windows
export const IS_MAC = navigator.userAgent.includes('Mac');
export const MOD = IS_MAC ? '⌥' : '^';
export const SCROLL_MOD = IS_MAC ? '⌘' : 'Alt';

import React, { useState } from 'react';
import { ChevronDown, ChevronRight, Cpu, Clock, Search, Code2, Lightbulb } from 'lucide-react';
import type { StructuredResult } from '../types';
import { CodeBlock } from './CodeBlock';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import rehypeSanitize from 'rehype-sanitize';
const REMARK_PLUGINS = [remarkGfm];
const REHYPE_PLUGINS = [rehypeSanitize];

// --- Utility functions ---

// #23 fix: module-level regex constants to avoid re-creation on each call
const CODE_FENCE_REGEX = /```[\s\S]*?```/g;
const CODE_BLOCK_REGEX = /```(\w+)?\n?([\s\S]*?)```/;

/** Check if the solution has text content outside of code fences. */
export function hasNonCodeContent(solution: string): boolean {
  const stripped = solution.replace(CODE_FENCE_REGEX, '').trim();
  return stripped.length > 20;
}

/** Extract language and raw code from a markdown code block, or return as-is. */
export function extractCode(solution: string): { lang: string; code: string } {
  const match = solution.match(CODE_BLOCK_REGEX);
  if (match) {
    return { lang: match[1] || 'python', code: match[2].trim() };
  }
  return { lang: 'python', code: solution.trim() };
}

// --- Shared components ---

export interface CollapsibleSectionProps {
  icon: React.ReactNode;
  title: string;
  className: string;
  defaultOpen?: boolean;
  children: React.ReactNode;
}

export const CollapsibleSection = React.memo(function CollapsibleSection({ icon, title, className, defaultOpen = true, children }: CollapsibleSectionProps) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className={`result-section ${className} ${open ? 'open' : 'collapsed'}`}>
      <button className="result-section-title" onClick={() => setOpen(!open)} type="button">
        <span className="result-section-title-left">
          {icon}
          {title}
        </span>
        {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
      </button>
      {open && <div className="result-section-content">{children}</div>}
    </div>
  );
});

/** Extract and render a code block from a solution string. */
function SolutionCodeBlock({ solution }: { solution: string }) {
  const { code, lang: codeLang } = extractCode(solution);
  return <CodeBlock code={code} language={codeLang} />;
}

/** Render a single LLM result with 3 collapsible sections. */
export const LLMResultBlock = React.memo(function LLMResultBlock({ result, meta }: {
  result: StructuredResult;
  meta: { provider: string; model: string; time: number | null } | null;
}) {
  return (
    <div className="audio-result-block">
      {meta && (
        <div className="result-header">
          <span className="result-header-item">
            <Cpu size={11} />
            {meta.provider
              ? `${meta.provider} / ${meta.model}`
              : meta.model}
          </span>
          {meta.time != null && (
            <span className="result-header-item">
              <Clock size={11} />
              用时 {meta.time.toFixed(1)}秒
            </span>
          )}
        </div>
      )}

      {result.analysis && (
        <CollapsibleSection
          icon={<Search size={12} />}
          title="题目分析"
          className="analysis"
          defaultOpen={true}
        >
          <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS}>{result.analysis}</ReactMarkdown>
        </CollapsibleSection>
      )}

      {result.solution && (
        <CollapsibleSection
          icon={<Code2 size={12} />}
          title="解决方案"
          className="solution"
          defaultOpen={true}
        >
          {hasNonCodeContent(result.solution) ? (
            <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS}>{result.solution}</ReactMarkdown>
          ) : (
            <SolutionCodeBlock solution={result.solution} />
          )}
        </CollapsibleSection>
      )}

      {result.key_points && (
        <CollapsibleSection
          icon={<Lightbulb size={12} />}
          title="要点总结"
          className="key-points"
          defaultOpen={true}
        >
          <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS}>{result.key_points}</ReactMarkdown>
        </CollapsibleSection>
      )}
    </div>
  );
});
