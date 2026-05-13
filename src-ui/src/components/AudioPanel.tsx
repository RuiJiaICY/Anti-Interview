import React, { useEffect, useRef } from 'react';
import { Loader2, X } from 'lucide-react';
import type { TranscriptSegment, AudioRound } from '../types';
import { MouseEventTracker } from './MouseEventTracker';
import { LLMResultBlock, MOD } from './shared';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import rehypeSanitize from 'rehype-sanitize';
const REMARK_PLUGINS = [remarkGfm];
const REHYPE_PLUGINS = [rehypeSanitize];
import '../styles/audio.css';

interface AudioPanelProps {
  completedRounds: AudioRound[];
  currentSegments: TranscriptSegment[];
  isCapturing: boolean;
  isThinking: boolean;
  onRemoveSegment?: (index: number) => void;
}

function formatTimestamp(ts: number): string {
  const d = new Date(ts);
  return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}

/** Render transcript segments as a list. */
function SegmentList({ segments, showInterim, onRemove }: {
  segments: TranscriptSegment[];
  showInterim?: boolean;
  onRemove?: (index: number) => void;
}) {
  const finalSegments = segments.filter((s) => s.isFinal && s.text.trim());
  const lastInterim = showInterim && segments.length > 0 && !segments[segments.length - 1].isFinal
    ? segments[segments.length - 1]
    : null;

  return (
    <>
      {finalSegments.map((seg, i) => (
        <div key={i} className="audio-segment user">
          <div className="audio-segment-header">
            <span className="audio-speaker user">用户</span>
            <div className="audio-segment-header-right">
              <span className="audio-timestamp">{formatTimestamp(seg.timestamp)}</span>
              {onRemove && (
                <button
                  className="audio-segment-remove"
                  onClick={() => onRemove(i)}
                  type="button"
                  title="删除"
                >
                  <X size={10} />
                </button>
              )}
            </div>
          </div>
          <div className="audio-segment-text">{seg.text}</div>
        </div>
      ))}

      {lastInterim && lastInterim.text.trim() && (
        <div className="audio-segment user interim">
          <div className="audio-segment-header">
            <span className="audio-speaker user">用户</span>
            <span className="audio-timestamp">{formatTimestamp(lastInterim.timestamp)}</span>
          </div>
          <div className="audio-segment-text">
            {lastInterim.text}
            <span className="audio-cursor" />
          </div>
        </div>
      )}
    </>
  );
}

function AudioPanelInner({ completedRounds, currentSegments, isCapturing, isThinking, onRemoveSegment }: AudioPanelProps) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const prevRoundsRef = useRef(completedRounds);
  /** When true, scroll is locked to LLM result — don't follow new transcript */
  const scrollLockedRef = useRef(false);

  // When a new LLM result arrives or streaming updates, scroll to it
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;

    const prev = prevRoundsRef.current;
    prevRoundsRef.current = completedRounds;

    // Detect if a round just received its LLM result (done streaming)
    const justResolved = completedRounds.find((r, i) =>
      r.llmResult && (!prev[i] || !prev[i].llmResult)
    );

    if (justResolved) {
      const divider = el.querySelector(`[data-round="${justResolved.roundNumber}"]`);
      if (divider) {
        divider.scrollIntoView({ behavior: 'smooth', block: 'start' });
      }
      // Lock scroll to LLM result — don't follow new transcript segments
      scrollLockedRef.current = true;
      return;
    }

    // Detect if streaming text is updating (scroll to follow streaming)
    const streamingRound = completedRounds.find((r, i) =>
      r.streamingText && (!prev[i] || prev[i].streamingText !== r.streamingText)
    );
    if (streamingRound) {
      const divider = el.querySelector(`[data-round="${streamingRound.roundNumber}"]`);
      if (divider) {
        divider.scrollIntoView({ behavior: 'auto', block: 'start' });
      }
      return;
    }
  }, [completedRounds]);

  // Separate effect for new transcript: only auto-scroll if not locked
  useEffect(() => {
    if (scrollLockedRef.current) return;
    const el = scrollRef.current;
    if (!el) return;
    const isNearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
    if (isNearBottom) {
      el.scrollTop = el.scrollHeight;
    }
  }, [currentSegments]);

  // Unlock scroll when user starts a new round (Ctrl+Enter commits segments)
  useEffect(() => {
    if (currentSegments.length === 0 && completedRounds.length > 0) {
      // Segments just cleared by round commit — unlock for next round
      scrollLockedRef.current = false;
    }
  }, [currentSegments.length, completedRounds.length]);

  const hasAnyTranscript = completedRounds.length > 0 ||
    currentSegments.some((s) => s.text.trim());
  const hasCurrentSegments = currentSegments.some((s) => s.text.trim());

  return (
    <MouseEventTracker>
    <div className="audio-panel" ref={scrollRef}>
      {/* Header */}
      <div className="audio-panel-header">
        <div className="audio-panel-header-left">
          <div className={`audio-indicator ${isCapturing ? 'active' : ''}`}>
            <span className="audio-indicator-dot" />
          </div>
          <span className="audio-panel-title">
            音频模式
          </span>
          {isCapturing && (
            <span className="audio-panel-status">监听中...</span>
          )}
        </div>
        <span className="audio-panel-hint">
          {MOD}A 切换 | {MOD}Enter 解题
        </span>
      </div>

      {/* Conversation view with rounds */}
      <div className="audio-transcript">
        {!hasAnyTranscript && isCapturing && (
          <div className="audio-empty">
            <div className="audio-waveform">
              <span /><span /><span /><span /><span />
            </div>
            <p>等待语音...</p>
          </div>
        )}

        {/* Completed rounds */}
        {completedRounds.map((round) => (
          <div key={round.roundNumber} className="audio-round">
            {/* Round segments */}
            <SegmentList segments={round.segments} />

            {/* Round divider */}
            <div className="audio-round-divider" data-round={round.roundNumber}>
              <span className="audio-round-divider-line" />
              <span className="audio-round-divider-label">
                Round {round.roundNumber} · {MOD}Enter
              </span>
              <span className="audio-round-divider-line" />
            </div>

            {/* LLM Response for this round */}
            {round.llmResult && round.resultMeta?.provider === 'error' ? (
              <div className="audio-round-error">
                <span>{round.resultMeta.model}</span>
              </div>
            ) : round.streamingText ? (
              <div className="audio-result-block audio-streaming-markdown">
                {round.llmResult ? (
                  <ReactMarkdown remarkPlugins={REMARK_PLUGINS} rehypePlugins={REHYPE_PLUGINS}>{round.streamingText}</ReactMarkdown>
                ) : (
                  <>
                    <pre style={{ margin: 0, whiteSpace: 'pre-wrap', fontFamily: 'inherit', fontSize: 'inherit' }}>{round.streamingText}</pre>
                    <span className="audio-cursor" />
                  </>
                )}
              </div>
            ) : round.llmResult ? (
              <LLMResultBlock result={round.llmResult} meta={round.resultMeta} />
            ) : (
              <div className="audio-round-thinking">
                <Loader2 size={14} className="audio-spinner" />
                <span>思考中...</span>
              </div>
            )}
          </div>
        ))}

        {/* Current (uncommitted) segments — new conversation after last round */}
        {hasCurrentSegments && (
          <div className="audio-current-round">
            {completedRounds.length > 0 && (
              <div className="audio-new-conversation-divider">
                <span className="audio-round-divider-line" />
                <span className="audio-new-conversation-label">
                  新对话
                </span>
                <span className="audio-round-divider-line" />
              </div>
            )}
            <SegmentList segments={currentSegments} showInterim onRemove={onRemoveSegment} />
          </div>
        )}

        {/* Interim-only: no final segments yet but there's a partial */}
        {!hasCurrentSegments && currentSegments.length > 0 && !currentSegments[currentSegments.length - 1].isFinal && (
          <div className="audio-current-round">
            <SegmentList segments={currentSegments} showInterim onRemove={onRemoveSegment} />
          </div>
        )}
      </div>

    </div>
    </MouseEventTracker>
  );
}

export const AudioPanel = React.memo(AudioPanelInner);
