import type {
  ErrorBody,
  Job,
  JobRequest,
  Opened,
  PathStep,
  ProjectMistake,
  ProjectOverview,
} from './types.ts';

/** Why a request gave nothing. A status of 0 means that no server answered. */
export class ApiError extends Error {
  readonly status: number;
  readonly errors: ProjectMistake[];

  constructor(status: number, message: string, errors: ProjectMistake[] = []) {
    super(message);
    this.status = status;
    this.errors = errors;
  }
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, init);
  } catch {
    throw new ApiError(0, 'Cannot reach the server.');
  }
  let body: unknown;
  try {
    body = await response.json();
  } catch {
    // The server always answers in JSON, so this is something in the way, such
    // as the development server without a server behind it.
    throw new ApiError(0, 'Cannot reach the server.');
  }
  if (!response.ok) {
    const { message, errors } = body as ErrorBody;
    throw new ApiError(response.status, message, errors);
  }
  return body as T;
}

export const getProject = () => request<ProjectOverview>('/api/project');
export const getJobs = () => request<Job[]>('/api/jobs');
export const getJob = (id: number) => request<Job>(`/api/jobs/${id}`);
export const cancelJob = (id: number) => request<Job>(`/api/jobs/${id}`, { method: 'DELETE' });
const post = <T>(path: string, body: unknown) =>
  request<T>(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
export const startJob = (body: JobRequest) => post<Job>('/api/jobs', body);
export const openNode = (id: number, path: PathStep[]) =>
  post<Opened>(`/api/jobs/${id}/open`, {
    path: path.map(({ node, way }) => ({ node, way })),
  });
