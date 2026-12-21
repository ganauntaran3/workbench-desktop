/* Runtime configuration from the Rust backend. Projects are stored in SQLite. */

export type Project = {
  /** Stable id used in URLs and saved board data. Lower case, no spaces. */
  id: string;
  name: string;
  /** Short label for chips and tags. */
  short: string;
  /** GitHub repositories as "owner/name"; an empty list is a local project. */
  repos: string[];
  /** Optional case-insensitive regex source that picks this project's PRs by title, head, or base branch.
   *  Leave it out when the whole repository belongs to the project. Stacked parents and children of
   *  matching PRs are always included so a stack is never cut in half. */
  match?: string;
  /** Regex source that ties Claude Code sessions (folder and prompts) and journal lines to the project. */
  history: string;
  description: string;
  /** "Start here" note shown in the project details. */
  brief: string;
};

export type RawConfig = {
  user: { name: string; greetingName: string };
  journal: {
    calendarFrom: string;
    calendarTo: string;
    leavePattern: string;
    /** Optional; public holidays. Defaults to DEFAULT_HOLIDAY_PATTERN. */
    holidayPattern?: string;
    placePattern: string;
  };
  projects: Project[];
};

/** Day-off kinds a journal day can have, from its labels. */
export type DayOff = "leave" | "holiday";

const DEFAULT_HOLIDAY_PATTERN = "holiday|libur|cuti bersama";

class WorkbenchConfig {
  readonly user: RawConfig["user"];
  projects: readonly Project[];
  /** First and last month (YYYY-MM) shown in the Updates calendar strip. */
  readonly calendarRange: { from: string; to: string };
  private readonly leave: RegExp;
  private readonly holiday: RegExp;
  private readonly place: RegExp;

  constructor(data: RawConfig) {
    this.user = data.user;
    this.projects = data.projects;
    this.calendarRange = { from: data.journal.calendarFrom, to: data.journal.calendarTo };
    this.leave = new RegExp(data.journal.leavePattern, "i");
    this.holiday = new RegExp(data.journal.holidayPattern ?? DEFAULT_HOLIDAY_PATTERN, "i");
    this.place = new RegExp(data.journal.placePattern, "i");
  }

  get defaultProject() {
    return this.projects[0];
  }

  /** The project with this id, or the default project for an unknown id. */
  findProject(id: string | null | undefined) {
    return this.projects.find((p) => p.id === id) ?? this.defaultProject;
  }

  hasProject(id: string | null | undefined) {
    return this.projects.some((p) => p.id === id);
  }

  /** Journal labels: "Leave"/"Sick" days, public holidays, and work places ("Home", "Office"). */
  isLeave(label: string) {
    return this.leave.test(label);
  }
  isHoliday(label: string) {
    return this.holiday.test(label);
  }
  /** "holiday" or "leave" when a label marks the day off ("cuti bersama" counts as a holiday), else null. */
  dayOff(labels: readonly string[]): DayOff | null {
    if (labels.some((l) => this.isHoliday(l))) return "holiday";
    if (labels.some((l) => this.isLeave(l))) return "leave";
    return null;
  }
  isPlace(label: string) {
    return this.place.test(label);
  }

  /** Initials for the avatar: "Ada Lovelace" → "AL". */
  get initials() {
    return this.user.name
      .split(/\s+/)
      .map((w) => w[0])
      .join("")
      .slice(0, 2)
      .toUpperCase();
  }
}

const currentYear = new Date().getFullYear();
const defaults: RawConfig = {
  user: { name: "Workbench", greetingName: "there" },
  journal: {
    calendarFrom: `${currentYear}-01`,
    calendarTo: `${currentYear}-12`,
    leavePattern: "leave|cuti|sick",
    placePattern: "^(home|office|wfh|wfo)$",
  },
  projects: [{ id: "personal", name: "Personal", short: "Personal", repos: [], history: "", description: "", brief: "" }],
};
export let config = new WorkbenchConfig(defaults);
export let projects = config.projects;

export function replaceProjects(next: readonly Project[]) {
  config.projects = projects = next;
}

export function configure(raw: Partial<RawConfig>) {
  config = new WorkbenchConfig({
    user: { ...defaults.user, ...raw.user },
    journal: { ...defaults.journal, ...raw.journal },
    projects: raw.projects?.length ? raw.projects : defaults.projects,
  });
  replaceProjects(config.projects);
}
