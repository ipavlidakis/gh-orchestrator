import Foundation

/// A date range for requesting GitHub Actions insights.
public enum ActionsInsightsPeriod: String, CaseIterable, Codable, Identifiable, Sendable {
    /// The last complete calendar month.
    case previousMonth
    /// Seven calendar days ending at the reference date.
    case last7Days
    /// Thirty calendar days ending at the reference date.
    case last30Days
    /// Ninety calendar days ending at the reference date.
    case last90Days

    /// The stable raw value identifying this period.
    public var id: String { rawValue }

    /// Resolves this period using the calendar's time zone and the supplied reference date.
    ///
    /// Rolling periods end at the reference date. The previous month ends at the start of the current month.
    public func dateInterval(
        containing now: Date,
        calendar: Calendar
    ) -> DateInterval {
        switch self {
        case .previousMonth:
            let components = calendar.dateComponents([.year, .month], from: now)
            guard
                let startOfCurrentMonth = calendar.date(from: components),
                let startOfPreviousMonth = calendar.date(byAdding: .month, value: -1, to: startOfCurrentMonth)
            else {
                return rollingDateInterval(dayCount: 30, endingAt: now, calendar: calendar)
            }

            return DateInterval(start: startOfPreviousMonth, end: startOfCurrentMonth)
        case .last7Days:
            return rollingDateInterval(dayCount: 7, endingAt: now, calendar: calendar)
        case .last30Days:
            return rollingDateInterval(dayCount: 30, endingAt: now, calendar: calendar)
        case .last90Days:
            return rollingDateInterval(dayCount: 90, endingAt: now, calendar: calendar)
        }
    }

    private func rollingDateInterval(
        dayCount: Int,
        endingAt now: Date,
        calendar: Calendar
    ) -> DateInterval {
        let start = calendar.date(byAdding: .day, value: -dayCount, to: now) ?? now
        return DateInterval(start: start, end: now)
    }
}
