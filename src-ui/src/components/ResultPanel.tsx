import React from 'react';
import { Cpu, Clock } from 'lucide-react';
import type { StructuredResult } from '../types';
import { MouseEventTracker } from './MouseEventTracker';
import { LLMResultBlock, SCROLL_MOD } from './shared';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import rehypeSanitize from 'rehype-sanitize';
const REMARK_PLUGINS = [remarkGfm];
const REHYPE_PLUGINS = [rehypeSanitize];
import '../styles/panels.css';

interface ResultPanelProps {
  result?: StructuredResult;
  /** Streaming markdown text (shown during streaming, replaces structured result). */
  streamingText?: string;
  /** Whether streaming is complete. */
  streamDone?: boolean;
  processingTime: number | null;
}

function formatTime(seconds: number): string {
  if (seconds < 1) return '<1';
  return seconds.toFixed(1);
}

function ResultPanelInner({ result, streamingText, streamDone, processingTime }: ResultPanelProps) {
  return (
    <MouseEventTracker>
    <div className="result-panel">
      {/* Compact header */}
      <div className="result-header">
        <span className="result-header-item">
          <Cpu size={11} />
          AI
        </span>
        {streamDone && processingTime != null && (
          <span className="result-header-item">
            <Clock size={11} />
            用时 {formatTime(processingTime)}秒
          </span>
        )}
      </div>

      {/* Streaming markdown mode */}
      {streamingText ? (
        <div className="audio-result-block audio-streaming-markdown">
          {streamDone ? (
            <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS}>{streamingText}</ReactMarkdown>
          ) : (
            <pre className="streaming-raw" style={{ whiteSpace: 'pre-wrap', wordBreak: 'break-word', margin: 0, fontFamily: 'inherit' }}>
              {streamingText}
            </pre>
          )}
          {!streamDone && <span className="audio-cursor" />}
        </div>
      ) : result ? (
        <LLMResultBlock result={result} meta={null} />
      ) : null}

      {/* Scroll hint */}
      <div className="scroll-hint">{SCROLL_MOD}+↑↓ 滚动</div>
    </div>
    </MouseEventTracker>
  );
}

export const ResultPanel = React.memo(ResultPanelInner);
