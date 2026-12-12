import { useEffect, useState } from 'react';
import { matchSearchError } from './api/matchSearchApi';

type RequestState<T> = { data: T } | { error: unknown };

export function useMatchRequest<T>(request: () => Promise<T>) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<RequestState<T>>();
  useEffect(() => {
    let active = true;
    void request().then(
      data => { if (active) setResult({ data }); },
      error => { if (active) setResult({ error }); },
    );
    return () => { active = false; };
  }, [request, attempt]);
  return { result, retry: () => { setResult(undefined); setAttempt(previous => previous + 1); } };
}

export function MatchRequestStatus({ result, loading, retry }: {
  result?: RequestState<unknown>; loading: string; retry: () => void;
}) {
  if (!result) return <p className="match-status" role="status">{loading}</p>;
  if ('data' in result) return null;
  const canRetry = result.error !== 'notFound' && result.error !== 'invalidInput';
  return <div className="match-status" role="status">
    <p>{matchSearchError(result.error)}</p>
    {canRetry && <button type="button" className="match-button" onClick={retry}>다시 시도</button>}
  </div>;
}
