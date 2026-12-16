// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// The record of an effect (m7-plan 4.2; P0-4): its Build run in a symbolic context once for each
/// combination of the facts it reads (found as M6's precompute finds a decoration's atoms: a run
/// that reads a new one starts the combinations again), each run's spec split into the program
/// kokeWM runs when the effect starts (what is known then: the driven values' ends, and every
/// value of the start symbols the frame needs) and the one it runs every frame (the look), and
/// the whole record made twice to see that Build gives the same. Past a cap of the contract, or
/// on what cannot be recorded, it throws an <see cref="EffectException"/> that names the effect.
/// </summary>
static class EffectRecorder
{
    /// <summary>The most values a case drives (the contract's).</summary>
    public const int MaxValues = 16;

    /// <summary>The most bindings of a continuing effect (the contract's).</summary>
    public const int MaxBindings = 4;

    /// <summary>The most segments of a value's motion (the contract's).</summary>
    public const int MaxSegments = 32;

    /// <summary>The longest wait or move of a segment, milliseconds (the contract's).</summary>
    public const int MaxSegmentMs = 5000;

    /// <summary>The most bytes of a program's code (DeclarationLimits.program_bytes at stage 4, which kokeWM never lowers).</summary>
    public const int MaxProgramBytes = 65_536;

    /// <summary>The highest weighted cost of a program, in units of about one add (DeclarationLimits.effect_cost at stage 4; koke-ir's weights, <see cref="IrCost"/>).</summary>
    public const int MaxProgramCost = 4096;

    /// <summary>The most inputs of a program (DeclarationLimits.program_inputs at stage 4).</summary>
    public const int MaxProgramInputs = 64;

    /// <summary>The farthest reach, logical pixels.</summary>
    public const double MaxReach = 512;

    /// <summary>The body <paramref name="effect"/> declares.</summary>
    /// <exception cref="EffectException">It cannot be recorded, or is past a cap.</exception>
    public static EffectBodyDecl Record(WindowEffect effect)
    {
        string name = effect.GetType().Name;
        if (!double.IsFinite(effect.Reach) || effect.Reach is < 0 or > MaxReach)
            throw new EffectException($"{name}'s reach is 0 to {MaxReach} logical pixels, not {effect.Reach}");
        if (!Enum.IsDefined(effect.Input)) throw new EffectException($"{name} draws from no input of an effect ({effect.Input})");
        var first = Once(effect, name);
        if (first != Once(effect, name))
            throw new EffectException($"{name}'s Build gives another effect when it runs again: it reads something besides its context (the clock, a random number, a field it changes)");
        return first;
    }

    static EffectBodyDecl Once(WindowEffect effect, string name)
    {
        var atoms = new List<EffectAtomKind>();
        while (true)
        {
            int known = atoms.Count;
            var cases = new List<EffectCaseDecl>();
            var bindings = new List<UiList<EffectBindingDecl>>();
            bool grew = false;
            for (uint mask = 0; mask < 1u << known; mask++)
            {
                var builder = new IrBuilder();
                var context = new EffectContext(builder, atom =>
                {
                    int at = atoms.IndexOf(atom);
                    if (at >= 0) return at < known && (mask & (1u << at)) != 0;
                    atoms.Add(atom);
                    return false;
                });
                var spec = IrBuilder.Recording(builder, () => Run(effect, context, name));
                if (atoms.Count > known)
                {
                    grew = true;
                    break;
                }
                var (compiled, bound) = new CaseCompiler(builder, spec, mask, name).Compile();
                cases.Add(compiled);
                bindings.Add(bound);
            }
            if (grew) continue;
            var body = bindings[0];
            if (bindings.Any(b => b != body))
                throw new EffectException($"{name} binds its values otherwise in another combination of the facts it reads: every case binds alike");
            if (body.Count > 0 && !effect.Kinds.HasFlag(EffectKinds.Move))
                throw new EffectException($"{name} binds values to an interaction, which only a continuing effect (EffectKinds.Move) has");
            return new EffectBodyDecl(
                [.. Enum.GetValues<EffectKinds>().Where(k => k != EffectKinds.All && effect.Kinds.HasFlag(k))],
                [.. atoms],
                [.. cases],
                effect.Input,
                (float)effect.Reach,
                body)
            {
                DefaultPackage = effect.DefaultPackage,
                StandsFor = effect.StandsFor,
                Shader = ShaderOf(effect, cases, name),
            };
        }
    }

    static EffectSpec Run(WindowEffect effect, EffectContext context, string name)
    {
        EffectSpec? spec;
        try
        {
            spec = effect.BuildIn(context);
        }
        catch (EffectException e)
        {
            throw new EffectException($"{name}: {e.Message}", e);
        }
        catch (Exception e)
        {
            throw new EffectException($"{name}'s Build threw: {e.Message}", e);
        }
        return spec ?? throw new EffectException($"{name}'s Build gave no effect");
    }

    /// <summary>What <paramref name="spec"/> draws every frame, in the order of the frame program's outputs (the contract's EffectOutput).</summary>
    internal static IEnumerable<(EffectOutputField Field, Sym Value)> Outputs(EffectSpec spec)
    {
        if (spec.Drawn is { } drawn)
        {
            yield return (EffectOutputField.DrawnLeft, drawn.Left);
            yield return (EffectOutputField.DrawnTop, drawn.Top);
            yield return (EffectOutputField.DrawnRight, drawn.Right);
            yield return (EffectOutputField.DrawnBottom, drawn.Bottom);
        }
        foreach (var (field, value) in new[]
        {
            (EffectOutputField.Alpha, spec.Opacity), (EffectOutputField.Rotation, spec.Rotation),
            (EffectOutputField.Squeeze, spec.Squeeze), (EffectOutputField.Crossfade, spec.Crossfade),
        })
        {
            if (value is { } v) yield return (field, v);
        }
        foreach (var param in spec.ShaderParams) yield return (EffectOutputField.ShaderParam, param);
    }

    // The effect's shader against its input and its cases' moving values (m7-stage4-freeze 1.2,
    // 1.5): what kokeWM refuses as INVALID, said here, naming the effect.
    static EffectShaderDecl? ShaderOf(WindowEffect effect, IReadOnlyList<EffectCaseDecl> cases, string name)
    {
        int moving = cases.Select(c => c.Outputs.Count(o => o == EffectOutputField.ShaderParam)).DefaultIfEmpty(0).Max();
        if (effect.Shader is not { } shader)
        {
            return moving == 0
                ? null
                : throw new EffectException($"{name} gives {moving} ShaderParams and draws with no shader (WindowEffect.Shader)");
        }
        int values = shader.Params.Count + moving;
        if (values > shader.Shader.MaxParams)
            throw new EffectException(
                $"{name}'s shader has {shader.Params.Count} static user values and {moving} ShaderParams: {values} are past the {shader.Shader.MaxParams} its kind ({shader.Shader.Kind}) takes");
        if (shader.Second == EffectSecond.Old && effect.Input != EffectInput.OldAndNew)
            throw new EffectException($"{name}'s shader reads the old content, which only an effect of input {EffectInput.OldAndNew} has");
        if (shader.Second is { } second && !Enum.IsDefined(second))
            throw new EffectException($"{name}'s shader reads no second input of an effect ({second})");
        return new EffectShaderDecl(shader.Shader.Key, [.. shader.Params], shader.Second);
    }

    /// <summary>One run's spec as its case: the two programs and what they read.</summary>
    sealed class CaseCompiler(IrBuilder builder, EffectSpec spec, uint mask, string name)
    {
        readonly List<int> _starts = [];
        readonly Dictionary<int, uint> _startAt = [];
        readonly List<EffectValue> _values = [.. spec.Values];

        string Where => mask == 0 ? name : $"{name} (facts {mask})";

        public (EffectCaseDecl, UiList<EffectBindingDecl>) Compile()
        {
            if (_values.Count > MaxValues) throw new EffectException($"{Where} drives {_values.Count} values, more than {MaxValues}");
            var channels = new HashSet<(EffectLookChannel, uint)>();
            foreach (var value in _values)
            {
                if (value is null) throw new EffectException($"{Where} lists a null value");
                if (value.Prop.Look == 0 && value.Prop.Key == 0) throw new EffectException($"{Where} drives a value of no prop (a default EffectProp)");
                if (!channels.Add((value.Prop.Look, value.Prop.Key))) throw new EffectException($"{Where} drives {Describe(value.Prop)} twice");
            }
            var values = _values.Select(Value).ToList();
            var outputs = Outputs();
            Cut(outputs.Select(o => o.Node));
            var frame = Program("frame", [.. outputs.Select(o => o.Node)], FrameInput);
            var start = Program("start", _starts, StartInput);
            var bindings = _values.Where(v => v.Binding is not null).Select(Binding).ToList();
            if (bindings.Count > MaxBindings) throw new EffectException($"{Where} binds {bindings.Count} values, more than {MaxBindings}");
            return (new EffectCaseDecl(mask, start, [.. values], frame, [.. outputs.Select(o => o.Field)]), [.. bindings]);
        }

        // The node of `value`, which must be this run's.
        int Node(Sym value)
        {
            try
            {
                return value.In(builder);
            }
            catch (EffectException e)
            {
                throw new EffectException($"{Where}: {e.Message}", e);
            }
        }

        static string Describe(EffectProp prop) => prop.Look != 0 ? $"its {prop.Look}" : $"its value {prop.Key}";

        // A start output's place for `node`, which kokeWM must know when the effect starts.
        uint Start(Sym value, string what)
        {
            int node = Node(value);
            if (builder.PhaseOf(node) == IrPhase.Frame)
                throw new EffectException($"{Where}: {what} is read every frame, but kokeWM needs it when the effect starts");
            return Place(node);
        }

        uint Place(int node)
        {
            if (!_startAt.TryGetValue(node, out uint at))
            {
                at = (uint)_starts.Count;
                _starts.Add(node);
                _startAt[node] = at;
            }
            return at;
        }

        EffectValueDecl Value(EffectValue value)
        {
            string of = Describe(value.Prop);
            uint from = Start(value.From, $"the start of {of}"), to = Start(value.To, $"the end of {of}");
            uint? velocity = value.Velocity is { } v ? Start(v, $"the velocity of {of}") : null;
            EffectMotionDecl motion = (value.Motion ?? spec.Animation) switch
            {
                EffectMotion.Animated a => new EffectMotionDecl.Animation(a.Animation),
                EffectMotion.Triggered t => new EffectMotionDecl.FromTrigger(t.Otherwise),
                EffectMotion.Configured c => new EffectMotionDecl.FromConfig(c.Path),
                EffectMotion.Stepped s => Segments(value, s.Steps, of),
                null => throw new EffectException($"{Where} moves {of} by no motion"),
                var other => throw new InvalidOperationException($"no motion {other}"),
            };
            return new(value.Prop, from, to, velocity, motion);
        }

        EffectMotionDecl.Segments Segments(EffectValue value, IReadOnlyList<EffectSegment> segments, string of)
        {
            if (segments.Count is 0 or > MaxSegments) throw new EffectException($"{Where} moves {of} in {segments.Count} segments, not 1 to {MaxSegments}");
            if (Node(segments[^1].To) != Node(value.To))
                throw new EffectException($"{Where}: the last segment of {of} goes elsewhere than its end (its To)");
            return new([.. segments.Select(s => new EffectSegmentDecl(Ms(s.Delay, $"a wait of {of}"), Ms(s.Duration, $"a segment of {of}"), Start(s.To, $"a segment's target of {of}"), s.Curve))]);
        }

        uint Ms(TimeSpan time, string what)
        {
            double ms = Math.Round(time.TotalMilliseconds);
            return ms is >= 0 and <= MaxSegmentMs
                ? (uint)ms
                : throw new EffectException($"{Where}: {what} takes {time.TotalMilliseconds} ms, not 0 to {MaxSegmentMs}");
        }

        List<(EffectOutputField Field, int Node)> Outputs() => [.. EffectRecorder.Outputs(spec).Select(o => (o.Field, Node(o.Value)))];

        // The values known at the start that the frame needs (the latest of them on each of its
        // paths) become start outputs, after the driven values' ends, in the order recorded.
        void Cut(IEnumerable<int> roots)
        {
            var cuts = new SortedSet<int>();
            var seen = new HashSet<int>();
            var pending = new Stack<int>(roots);
            while (pending.TryPop(out int n))
            {
                if (!seen.Add(n)) continue;
                if (builder.PhaseOf(n) == IrPhase.Start)
                {
                    cuts.Add(n);
                    continue;
                }
                foreach (int operand in builder.OperandsOf(n)) pending.Push(operand);
            }
            foreach (int n in cuts) Place(n);
        }

        IrInput? FrameInput(int node) => builder.LeafOf(node) switch
        {
            DrivenLeaf d => _values.IndexOf(d.Value) is int at and >= 0
                ? new IrInput.Driven((uint)at)
                : throw new EffectException($"{Where}'s look reads a driven value ({Describe(d.Value.Prop)}) that its Values do not list"),
            FrameLeaf f => new IrInput.Frame(f.Symbol),
            ConfigLeaf c => new IrInput.Config(c.Path),
            _ when builder.PhaseOf(node) == IrPhase.Start => new IrInput.StartOutput(_startAt[node]),
            _ => null,
        };

        IrInput? StartInput(int node) => builder.LeafOf(node) switch
        {
            StartLeaf s => new IrInput.Start(s.Symbol),
            ConfigLeaf c => new IrInput.Config(c.Path),
            null => null,
            var other => throw new InvalidOperationException($"the start program reads {other}"),
        };

        IrProgramDecl Program(string entry, List<int> stored, Func<int, IrInput?> readAs)
        {
            var (code, inputs) = builder.Encode(entry, stored, readAs);
            if (code.Count > MaxProgramBytes)
                throw new EffectException($"{Where}'s {entry} program is {code.Count} bytes, more than {MaxProgramBytes}");
            if (inputs.Count > MaxProgramInputs)
                throw new EffectException($"{Where}'s {entry} program reads {inputs.Count} inputs, more than {MaxProgramInputs}");
            var cost = IrCost.Of(code);
            if (cost.Units > MaxProgramCost)
            {
                var (op, type, count, _) = cost.ByOp[0];
                throw new EffectException(
                    $"{Where}'s {entry} program costs {cost.Units} units, more than kokeWM's {MaxProgramCost} for an effect's program " +
                    $"(each op weighs its worst time in adds: here {count} {IrOpTable.Mnemonic(op)} at {IrOpTable.Weight(op, type)} units each)");
            }
            return new(code, [.. inputs]);
        }

        EffectBindingDecl Binding(EffectValue value)
        {
            var binding = value.Binding!;
            if (binding.Source is not (UiInteraction.WindowDrag or UiInteraction.WindowResize))
                throw new EffectException($"{Where} binds {Describe(value.Prop)} to {binding.Source}: an effect follows the window's drag or resize only");
            if (binding.Component == UiInputComponent.Angle)
                throw new EffectException($"{Where} binds {Describe(value.Prop)} to {Decorations.CursorTree.AngleOutside} (an effect's)");
            return new(value.Prop, binding.Source, binding.Component, binding.Stages);
        }
    }
}
