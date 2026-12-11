import { memo } from "react";
import { ArrowUpDownIcon } from "lucide-react";

import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import {
  ACTIVITY_THRESHOLD_OPTIONS,
  RADAR_FILTER_OPTIONS,
  RADAR_SORT_OPTIONS,
  type ActivityThreshold,
  type RadarFilter,
  type RadarSort,
} from "@/lib/activity";
import { cn } from "@/lib/utils";

const RADAR_DOTS: Record<RadarFilter, string> = {
  all: "bg-muted-foreground/40",
  active: "bg-success",
  modified: "bg-warning",
  agents: "bg-agent",
  needsAlignment: "bg-info",
  conflicts: "bg-danger",
};

function isActivityThreshold(value: string): value is ActivityThreshold {
  return ACTIVITY_THRESHOLD_OPTIONS.some((option) => option.value === value);
}

function isRadarSort(value: string): value is RadarSort {
  return RADAR_SORT_OPTIONS.some((option) => option.value === value);
}

export interface FilterRailProps {
  radarFilter: RadarFilter;
  counts: Record<RadarFilter, number>;
  radarSort: RadarSort;
  threshold: ActivityThreshold;
  settingsBusy: boolean;
  visibleCount: number;
  totalCount: number;
  onFilterChange: (next: RadarFilter) => void;
  onSortChange: (next: RadarSort) => void;
  onThresholdChange: (next: ActivityThreshold) => void;
}

export const FilterRail = memo(function FilterRail({
  radarFilter,
  counts,
  radarSort,
  threshold,
  settingsBusy,
  visibleCount,
  totalCount,
  onFilterChange,
  onSortChange,
  onThresholdChange,
}: FilterRailProps) {
  return (
    <div className="flex h-10 shrink-0 items-center gap-2 border-b border-border/60 px-3">
      <ToggleGroup
        type="single"
        value={radarFilter}
        onValueChange={(value) => {
          const option = RADAR_FILTER_OPTIONS.find(
            (candidate) => candidate.value === value,
          );
          if (option) {
            onFilterChange(option.value);
          }
        }}
        className="h-7"
        aria-label="Radar filters"
        rovingFocus={false}
      >
        {RADAR_FILTER_OPTIONS.map((option) => (
          <ToggleGroupItem
            key={option.value}
            value={option.value}
            className={cn(
              "h-7 gap-1.5 px-2 text-[11px] text-muted-foreground",
              option.value === "conflicts" &&
                counts.conflicts > 0 &&
                "text-danger data-[state=on]:bg-danger/10 data-[state=on]:text-danger",
            )}
          >
            <span
              aria-hidden
              className={cn(
                "size-1.5 rounded-full",
                RADAR_DOTS[option.value],
              )}
            />
            <span className="whitespace-nowrap">{option.label}</span>
            <span className="shrink-0 font-mono text-[10px] whitespace-nowrap text-muted-foreground/70 tabular">
              {counts[option.value]}
            </span>
          </ToggleGroupItem>
        ))}
      </ToggleGroup>

      <div className="ml-auto flex shrink-0 items-center gap-1.5">
        <Select
          value={radarSort}
          onValueChange={(value) => {
            if (isRadarSort(value)) {
              onSortChange(value);
            }
          }}
          disabled={settingsBusy}
        >
          <SelectTrigger
            size="sm"
            aria-label="Sort repositories"
            className="h-6 gap-1 border-border/60 bg-transparent px-1.5 font-mono text-[10px] text-muted-foreground shadow-none hover:bg-accent/50 hover:text-foreground data-[size=sm]:h-6 [&_svg:not([class*='size-'])]:size-3"
          >
            <ArrowUpDownIcon aria-hidden className="size-2.5 opacity-70" />
            <SelectValue />
          </SelectTrigger>
          <SelectContent align="end">
            <SelectGroup>
              {RADAR_SORT_OPTIONS.map((option) => (
                <SelectItem
                  key={option.value}
                  value={option.value}
                  className="text-xs"
                >
                  {option.label}
                </SelectItem>
              ))}
            </SelectGroup>
          </SelectContent>
        </Select>
        <ToggleGroup
          type="single"
          value={threshold}
          onValueChange={(value) => {
            if (isActivityThreshold(value)) {
              onThresholdChange(value);
            }
          }}
          className="h-6"
          aria-label="Activity threshold"
          rovingFocus={false}
          disabled={settingsBusy}
        >
          {ACTIVITY_THRESHOLD_OPTIONS.map((option) => (
            <ToggleGroupItem
              key={option.value}
              value={option.value}
              className="h-6 min-w-0 px-1.5 font-mono text-[10px] text-muted-foreground tabular"
            >
              {option.label.replace(/\s/g, "")}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        <span className="shrink-0 font-mono text-[10px] whitespace-nowrap text-muted-foreground tabular">
          {visibleCount}/{totalCount}
          <span className="hidden min-[760px]:inline"> repos</span>
        </span>
      </div>
    </div>
  );
});
